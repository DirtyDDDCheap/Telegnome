//! The list of languages.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;
use tdlib_rs::enums::LocalizationTargetInfo;
use tdlib_rs::functions;
use tdlib_rs::types::LanguagePackInfo;

use super::{Choice, choose, restart_text};
use crate::components::widgets::{confirm, leave_search};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::language_pack;
use crate::modules::preferences::Language;

const WIDTH: i32 = 400;
const HEIGHT: i32 = 600;

struct Row {
    choice: Choice,
    row: adw::ActionRow,
    mark: gtk::Image,
    spinner: adw::Spinner,
}

struct Picker {
    /// The languages of the app and custom packs.
    own: gtk::ListBox,
    official: gtk::ListBox,
    /// The official ones under their heading, or a spinner until they are there.
    stack: gtk::Stack,
    toasts: adw::ToastOverlay,
    rows: RefCell<Vec<Row>>,
    is_busy: Cell<bool>,
    on_change: Box<dyn Fn()>,
}

pub fn present(parent: &impl IsA<gtk::Widget>, on_change: impl Fn() + 'static) {
    let list = || {
        gtk::ListBox::builder()
            .css_classes(["boxed-list"])
            .selection_mode(gtk::SelectionMode::None)
            .build()
    };
    let picker = Rc::new(Picker {
        own: list(),
        official: list(),
        stack: gtk::Stack::builder().vhomogeneous(false).build(),
        toasts: adw::ToastOverlay::new(),
        rows: RefCell::default(),
        is_busy: Cell::new(false),
        on_change: Box::new(on_change),
    });

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search"))
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(6)
        .build();
    let heading = gtk::Label::builder()
        .label(gettext("Official Translations"))
        .css_classes(["heading"])
        .xalign(0.0)
        .build();
    let nothing = gtk::Label::builder()
        .label(gettext("No Results Found"))
        .css_classes(["dim-label"])
        .margin_top(12)
        .margin_bottom(12)
        .build();
    picker.official.set_placeholder(Some(&nothing));
    let official = gtk::Box::new(gtk::Orientation::Vertical, 12);
    official.append(&heading);
    official.append(&picker.official);
    let spinner = adw::Spinner::builder().height_request(32).build();
    picker.stack.add_named(&spinner, Some("loading"));
    picker.stack.add_named(&official, Some("list"));

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .margin_top(6)
        .margin_bottom(18)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&picker.own);
    content.append(&picker.stack);
    picker.toasts.set_child(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&adw::Clamp::builder().child(&content).build())
            .build(),
    ));
    let view = adw::ToolbarView::builder().content(&picker.toasts).build();
    view.add_top_bar(&adw::HeaderBar::new());
    view.add_top_bar(&search);
    let dialog = adw::Dialog::builder()
        .title(gettext("Language"))
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&view)
        .build();

    for language in Language::ALL {
        let choice = Choice::BuiltIn(language);
        // Telegram has a Ukrainian translation as well.
        let origin = match language {
            Language::System => "",
            Language::English | Language::Ukrainian => "Telegnome",
        };
        picker.add_row(&picker.own, choice, &language.label(), origin, true);
    }
    picker.show_choice();
    follow_search(&search, &picker.own);
    follow_search(&search, &picker.official);
    search.connect_stop_search(leave_search);
    // The rows only know the picker weakly: the dialog keeps it.
    let kept = picker.clone();
    dialog.connect_closed(move |_| kept.rows.borrow_mut().clear());
    dialog.present(Some(parent));
    relm4::spawn_local(async move { picker.load().await });
}

fn follow_search(search: &gtk::SearchEntry, list: &gtk::ListBox) {
    let entry = search.downgrade();
    list.set_filter_func(move |row| {
        let Some(query) = entry.upgrade().map(|entry| entry.text().to_lowercase()) else {
            return true;
        };
        row.downcast_ref::<adw::ActionRow>().is_none_or(|row| {
            let subtitle = row.subtitle().unwrap_or_default();
            [row.title(), subtitle]
                .iter()
                .any(|name| name.to_lowercase().contains(query.trim()))
        })
    });
    let list = list.downgrade();
    search.connect_search_changed(move |_| {
        if let Some(list) = list.upgrade() {
            list.invalidate_filter();
        }
    });
}

impl Picker {
    async fn load(self: &Rc<Self>) {
        let packs = match call(functions::get_localization_target_info(false, client_id())).await {
            Ok(LocalizationTargetInfo::LocalizationTargetInfo(info)) => info.language_packs,
            Err(error) => {
                self.stack.set_visible(false);
                self.add_missing_choice();
                self.tell(&error.to_string());
                return;
            }
        };
        for pack in packs {
            self.add_pack(pack);
        }
        self.stack.set_visible_child_name("list");
        self.add_missing_choice();
    }

    /// The pack in use, when Telegram's list doesn't have it.
    fn add_missing_choice(self: &Rc<Self>) {
        let is_listed =
            |choice: &Choice| self.rows.borrow().iter().any(|row| row.choice == *choice);
        if let Some(pack) = language_pack::chosen()
            && !is_listed(&Choice::Pack(pack.id.clone()))
        {
            self.add_pack(LanguagePackInfo {
                id: pack.id,
                name: pack.name.clone(),
                native_name: pack.name,
                ..Default::default()
            });
        }
        self.show_choice();
    }

    fn add_pack(self: &Rc<Self>, pack: LanguagePackInfo) {
        // The app itself is in English.
        if pack.id == "en" {
            return;
        }
        let list = if pack.is_official {
            &self.official
        } else {
            &self.own
        };
        let choice = Choice::Pack(pack.id.clone());
        let row = self.add_row(
            list,
            choice.clone(),
            &pack.native_name,
            &pack.name,
            pack.is_official,
        );
        if pack.is_official {
            return;
        }
        let delete = gtk::Button::builder()
            .icon_name("ggram-delete-symbolic")
            .tooltip_text(gettext("Delete"))
            .css_classes(["flat", "circular"])
            .valign(gtk::Align::Center)
            .build();
        let picker = Rc::downgrade(self);
        delete.connect_clicked(move |button| {
            let (picker, choice) = (picker.clone(), choice.clone());
            confirm(
                button,
                &gettext("Are you sure you want to remove this language pack?"),
                "",
                &gettext("Delete"),
                move || {
                    if let Some(picker) = picker.upgrade() {
                        picker.delete(choice.clone());
                    }
                },
            );
        });
        row.add_suffix(&delete);
    }

    fn add_row(
        self: &Rc<Self>,
        list: &gtk::ListBox,
        choice: Choice,
        title: &str,
        subtitle: &str,
        is_official: bool,
    ) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .activatable(true)
            .build();
        if subtitle != title {
            row.set_subtitle(subtitle);
        }
        let mark = gtk::Image::from_icon_name("ggram-check-symbolic");
        mark.add_css_class("accent");
        let spinner = adw::Spinner::new();
        spinner.set_visible(false);
        row.add_suffix(&mark);
        row.add_suffix(&spinner);
        let (picker, target) = (Rc::downgrade(self), choice.clone());
        row.connect_activated(move |_| {
            if let Some(picker) = picker.upgrade() {
                picker.pick(target.clone(), is_official);
            }
        });
        list.append(&row);
        self.rows.borrow_mut().push(Row {
            choice,
            row: row.clone(),
            mark,
            spinner,
        });
        row
    }

    fn show_choice(&self) {
        let current = Choice::current();
        for row in self.rows.borrow().iter() {
            row.mark.set_visible(row.choice == current);
            row.spinner.set_visible(false);
        }
    }

    fn pick(self: &Rc<Self>, choice: Choice, is_official: bool) {
        if self.is_busy.get() || Choice::current() == choice {
            return;
        }
        self.is_busy.set(true);
        for row in self.rows.borrow().iter() {
            row.spinner.set_visible(row.choice == choice);
        }
        let picker = self.clone();
        relm4::spawn_local(async move {
            let result = choose(&choice, is_official).await;
            picker.is_busy.set(false);
            picker.show_choice();
            match result {
                Ok(()) => {
                    (picker.on_change)();
                    picker.tell(&restart_text());
                }
                Err(error) => picker.tell(&error.to_string()),
            }
        });
    }

    fn delete(self: &Rc<Self>, choice: Choice) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            if let Err(error) = delete(&choice).await {
                picker.tell(&error.to_string());
                return;
            }
            let mut rows = picker.rows.borrow_mut();
            if let Some(place) = rows.iter().position(|row| row.choice == choice) {
                picker.own.remove(&rows.remove(place).row);
            }
            drop(rows);
            picker.show_choice();
            (picker.on_change)();
        });
    }

    fn tell(&self, text: &str) {
        self.toasts.dismiss_all();
        let toast = adw::Toast::new(text);
        toast.set_use_markup(false);
        self.toasts.add_toast(toast);
    }
}

/// The app's own language takes the place of a deleted one.
async fn delete(choice: &Choice) -> Result<(), TdError> {
    let Choice::Pack(id) = choice else {
        return Ok(());
    };
    if Choice::current() == *choice {
        let language = crate::modules::preferences::load().language;
        choose(&Choice::BuiltIn(language), true).await?;
        // TDLib doesn't delete the one in use.
        super::download::stop_using().await?;
    }
    call(functions::delete_language_pack(id.clone(), client_id())).await
}
