//! Messages in another language, translated by Telegram's servers.

pub mod bar;
pub mod choice;
pub mod detect;
mod languages;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tdlib_rs::enums::FormattedText as Translated;
use tdlib_rs::functions;
use tdlib_rs::types::FormattedText;

use crate::components::clipboard;
use crate::components::message_bubble::MessageRow;
use crate::components::widgets::MenuEntry;
use crate::libs::tdlib::{self, call};
use crate::modules::{markup, preferences};
use languages::Language;

const WIDTH: i32 = 460;
const MAX_HEIGHT: i32 = 420;
const SHORT_LINES: i32 = 3;

pub fn menu_entry(row: &MessageRow) -> Option<MenuEntry> {
    let has_text = row.shown_text().chars().any(char::is_alphabetic);
    (has_text && row.scheduled.is_none()).then(|| MenuEntry {
        label: gettext("Translate"),
        action: "msg.translate",
        target: Some(row.id),
    })
}

/// The language to translate to: the one picked last, else that of the app.
pub fn language_code() -> String {
    let picked = preferences::load().translate_to;
    if !picked.is_empty() {
        return picked;
    }
    app_language()
}

fn app_language() -> String {
    let names = glib::language_names();
    names.first().map_or_else(String::new, |name| code_of(name))
}

fn code_of(locale: &str) -> String {
    locale
        .split(['_', '.', '@'])
        .next()
        .unwrap_or("")
        .to_owned()
}

/// The languages that the user reads: picked in the settings, or else that of the app and that
/// of the system.
pub fn kept_languages() -> Vec<String> {
    if let Some(kept) = preferences::load().kept_languages {
        return kept;
    }
    let system = std::env::var("LANG").map_or_else(|_| String::new(), |locale| code_of(&locale));
    let mut kept = vec![app_language()];
    if !kept.contains(&system) {
        kept.push(system);
    }
    kept.retain(|code| languages::is_known(code));
    kept
}

/// For the settings.
pub fn kept_names() -> String {
    let names: Vec<String> = kept_languages()
        .iter()
        .map(|code| languages::name(code))
        .collect();
    names.join(", ")
}

#[derive(Clone)]
struct Translation {
    chat_id: i64,
    message_id: i64,
    languages: Rc<Vec<Language>>,
    text: gtk::Label,
    pages: gtk::Stack,
    copy: gtk::Button,
    translated: Rc<RefCell<FormattedText>>,
    /// Drops the answer for a language that is no longer picked.
    generation: Rc<Cell<u32>>,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    message_id: i64,
    original: &FormattedText,
) {
    let languages = Rc::new(languages::all());
    let names: Vec<&str> = languages.iter().map(|it| it.name.as_str()).collect();
    let language = adw::ComboRow::builder()
        .title(gettext("Translate to"))
        .model(&gtk::StringList::new(&names))
        .expression(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            gtk::Expression::NONE,
            "string",
        ))
        .enable_search(true)
        .search_match_mode(gtk::StringFilterMatchMode::Substring)
        .build();
    let code = language_code();
    let picked = languages.iter().position(|it| it.code == code);
    let picked = picked.or_else(|| languages.iter().position(|it| it.code == "en"));
    language.set_selected(picked.unwrap_or_default() as u32);

    let pages = gtk::Stack::builder()
        .vhomogeneous(false)
        .interpolate_size(true)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .build();
    let text = text_label();
    let spinner = adw::Spinner::builder().height_request(20).build();
    pages.add_named(&spinner, Some("loading"));
    pages.add_named(&text, Some("text"));
    let copy = gtk::Button::builder()
        .label(gettext("Copy to Clipboard"))
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action"])
        .sensitive(false)
        .build();
    let translation = Translation {
        chat_id,
        message_id,
        languages,
        text,
        pages: pages.clone(),
        copy: copy.clone(),
        translated: Rc::default(),
        generation: Rc::default(),
    };

    let source = text_label();
    source.set_markup(&markup::formatted(original));
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(6)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    let choice = adw::PreferencesGroup::new();
    choice.add(&language);
    content.append(&choice);
    content.append(&card(&gettext("Original"), &shortened(&source)));
    content.append(&card(&gettext("Translation"), &pages));
    content.append(&copy);

    let view = adw::ToolbarView::builder()
        .content(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(MAX_HEIGHT)
                .child(&content)
                .build(),
        )
        .build();
    view.add_top_bar(&adw::HeaderBar::new());
    let dialog = adw::Dialog::builder()
        .title(gettext("Translate"))
        .content_width(WIDTH)
        .child(&view)
        .build();

    let shown = translation.clone();
    language.connect_selected_notify(move |row| {
        let Some(language) = shown.languages.get(row.selected() as usize) else {
            return;
        };
        let code = language.code;
        preferences::update(|preferences| preferences.translate_to = code.to_owned());
        shown.load(code);
    });
    if let Some(language) = translation.languages.get(language.selected() as usize) {
        translation.load(language.code);
    }
    let closed = dialog.downgrade();
    copy.connect_clicked(move |copy| {
        clipboard::copy(&copy.clipboard(), translation.translated.borrow().clone());
        if let Some(dialog) = closed.upgrade() {
            dialog.close();
        }
    });
    dialog.present(Some(parent));
}

impl Translation {
    fn load(&self, code: &'static str) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.copy.set_sensitive(false);
        self.pages.set_visible_child_name("loading");
        let shown = self.clone();
        relm4::spawn_local(async move {
            let answer = call(functions::translate_message_text(
                shown.chat_id,
                shown.message_id,
                code.to_owned(),
                String::new(),
                tdlib::client_id(),
            ))
            .await;
            if shown.generation.get() != generation {
                return;
            }
            match answer {
                Ok(Translated::FormattedText(text)) => {
                    shown.text.set_markup(&markup::formatted(&text));
                    shown.copy.set_sensitive(!text.text.is_empty());
                    shown.translated.replace(text);
                }
                Err(error) => shown.text.set_text(&error.to_string()),
            }
            shown.pages.set_visible_child_name("text");
        });
    }
}

fn text_label() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0)
        .selectable(true)
        .can_focus(false)
        .build()
}

/// The first lines of a text, and a button for the rest.
fn shortened(text: &gtk::Label) -> gtk::Box {
    text.set_lines(SHORT_LINES);
    text.set_ellipsize(pango::EllipsizeMode::End);
    let more = gtk::Button::builder()
        .label(gettext("Show More"))
        .halign(gtk::Align::Start)
        .css_classes(["flat", "translate-more"])
        .visible(false)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(text);
    content.append(&more);

    let button = more.downgrade();
    text.connect_map(move |label| {
        let (label, button) = (label.downgrade(), button.clone());
        glib::idle_add_local_once(move || {
            if let (Some(label), Some(button)) = (label.upgrade(), button.upgrade()) {
                button.set_visible(label.layout().is_ellipsized());
            }
        });
    });
    let label = text.downgrade();
    more.connect_clicked(move |more| {
        if let Some(label) = label.upgrade() {
            label.set_lines(-1);
            label.set_ellipsize(pango::EllipsizeMode::None);
        }
        more.set_visible(false);
    });
    content
}

fn card(title: &str, text: &impl IsA<gtk::Widget>) -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let heading = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .css_classes(["heading"])
        .build();
    let card = adw::Bin::builder()
        .child(text)
        .css_classes(["card", "translate-text"])
        .build();
    group.append(&heading);
    group.append(&card);
    group
}
