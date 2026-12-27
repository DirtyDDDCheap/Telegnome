//! Picks the wallpaper of all chats or of one: a gallery, then a page that tries it on.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio};
use tdlib_rs::enums::{BackgroundFill, BackgroundType, Backgrounds, InputBackground, InputFile};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Background, BackgroundFillFreeformGradient, BackgroundFillSolid, BackgroundTypeFill,
    BackgroundTypeWallpaper, Document, File, InputBackgroundLocal, InputBackgroundRemote,
    InputFileLocal,
};

use super::backdrop::{Backdrop, Look};
use super::is_dark;
use super::maker::{self, Draft};
use crate::components::widgets::{confirm, icon_button};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::preferences;
use crate::modules::store::SharedStore;

const TILE: (i32, i32) = (106, 163);

/// Fills to start with: one color for a calm page, four for Telegram's soft gradients.
const FILLS: [&[i32]; 6] = [
    &[0x0e_16_21],
    &[0x17_17_1a],
    &[0xd6_e2_ee],
    &[0xdb_dd_bb, 0x6b_a5_87, 0xd5_d8_8d, 0x88_b8_84],
    &[0x59_8b_f6, 0x7a_5e_ef, 0xd6_7c_ff, 0xf3_8b_58],
    &[0x0f_1b_2d, 0x2b_1e_4a, 0x14_33_48, 0x1c_1c_38],
];

/// Whose wallpaper is picked.
#[derive(Clone, Debug)]
pub enum Target {
    AllChats,
    Chat {
        id: i64,
        name: String,
        /// Only Premium users set it for the other person as well.
        can_share: bool,
    },
}

/// What a tile stands for.
#[derive(Clone)]
enum Choice {
    /// The app's own pattern.
    Pattern,
    None,
    /// Colors and a drawing of the user's own.
    Own,
    Telegram(Box<Background>),
    File(PathBuf),
}

struct Picker {
    store: SharedStore,
    target: Target,
    dialog: adw::Dialog,
    navigation: adw::NavigationView,
    toasts: adw::ToastOverlay,
    grid: gtk::FlowBox,
    /// Telegram's drawings, for wallpapers of one's own.
    patterns: RefCell<Vec<Background>>,
    on_changed: Box<dyn Fn()>,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    target: Target,
    on_changed: impl Fn() + 'static,
) {
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(3)
        .max_children_per_line(3)
        .homogeneous(true)
        .column_spacing(12)
        .row_spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .margin_top(4)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["wallpaper-grid"])
        .build();
    let navigation = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    let title = gettext("Chat Wallpaper");
    let picker = Rc::new(Picker {
        store: store.clone(),
        target,
        dialog: adw::Dialog::builder()
            .title(&title)
            .content_width(400)
            .content_height(720)
            .child(&toasts)
            .build(),
        navigation,
        toasts,
        grid,
        patterns: RefCell::default(),
        on_changed: Box::new(on_changed),
    });
    picker.show_gallery(&title);
    picker.dialog.present(Some(parent));

    let kept = RefCell::new(Some(picker.clone()));
    picker.dialog.connect_closed(move |_| drop(kept.take()));
    picker.load();
}

fn page(
    title: &str,
    content: &impl IsA<gtk::Widget>,
    end: Option<&gtk::Button>,
) -> adw::NavigationPage {
    let header = adw::HeaderBar::new();
    if let Some(end) = end {
        header.pack_end(end);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    adw::NavigationPage::new(&view, title)
}

impl Picker {
    fn show_gallery(self: &Rc<Self>, title: &str) {
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&self.grid)
            .build();
        let file = icon_button("ggram-attach-symbolic", &gettext("Select From File"));
        let picker = Rc::downgrade(self);
        file.connect_clicked(move |_| {
            if let Some(picker) = picker.upgrade() {
                picker.pick_file();
            }
        });
        self.navigation.add(&page(title, &scroller, Some(&file)));
    }

    /// The background in use, by its id; 0 for one that has none.
    fn current(&self) -> Option<i64> {
        let store = self.store.borrow();
        match &self.target {
            Target::AllChats => {
                let own = store.default_backgrounds[usize::from(is_dark())].as_ref();
                own.filter(|_| preferences::load().wallpaper)
                    .map(|background| background.id)
            }
            Target::Chat { id, .. } => {
                let own = store.chats.get(id)?.background.as_ref()?;
                Some(own.background.id)
            }
        }
    }

    fn load(self: &Rc<Self>) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_installed_backgrounds(is_dark(), client_id());
            let found = match call(request).await {
                Ok(Backgrounds::Backgrounds(found)) => found.backgrounds,
                Err(error) => {
                    picker.toast(&error.to_string());
                    Vec::new()
                }
            };
            picker.fill(found);
        });
    }

    fn fill(self: &Rc<Self>, installed: Vec<Background>) {
        let current = self.current();
        let has_wallpaper = preferences::load().wallpaper;
        self.grid.remove_all();
        if let Target::AllChats = self.target {
            let is_pattern = has_wallpaper && current.is_none();
            self.add_tile(Choice::Pattern, &gettext("Pattern"), is_pattern);
            self.add_tile(Choice::None, &gettext("No Wallpaper"), !has_wallpaper);
        } else if current.is_some() {
            self.add_tile(Choice::None, &gettext("Remove Wallpaper"), false);
        }
        self.add_tile(Choice::Own, &gettext("Create Your Own"), false);
        self.patterns.replace(maker::patterns(&installed));
        for background in installed {
            let is_current = current == Some(background.id) && background.id != 0;
            self.add_tile(
                Choice::Telegram(Box::new(background)),
                &gettext("Wallpaper"),
                is_current,
            );
        }
        for colors in FILLS {
            self.add_tile(
                Choice::Telegram(Box::new(plain_colors(colors))),
                &gettext("Colors"),
                false,
            );
        }
    }

    fn add_tile(self: &Rc<Self>, choice: Choice, label: &str, is_current: bool) {
        let content: gtk::Widget = match &choice {
            Choice::Telegram(background) => {
                let backdrop = Backdrop::small();
                backdrop.show(Some(Look {
                    background: (**background).clone(),
                    dimming: 0,
                }));
                backdrop.widget().clone().upcast()
            }
            Choice::Pattern => gtk::Box::builder()
                .css_classes(["chat-ground", "chat-wallpaper"])
                .build()
                .upcast(),
            Choice::None | Choice::Own | Choice::File(_) => gtk::Label::builder()
                .label(label)
                .wrap(true)
                .justify(gtk::Justification::Center)
                .build()
                .upcast(),
        };
        let frame = gtk::Overlay::builder()
            .child(&content)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["wallpaper-frame"])
            .build();
        frame.set_size_request(TILE.0, TILE.1);
        if is_current {
            let check = gtk::Image::from_icon_name("ggram-check-symbolic");
            check.add_css_class("wallpaper-check");
            check.set_halign(gtk::Align::End);
            check.set_valign(gtk::Align::End);
            frame.add_overlay(&check);
        }
        let button = gtk::Button::builder()
            .child(&frame)
            .tooltip_text(label)
            .css_classes(["flat", "wallpaper-choice"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        self.add_removal(&button, &choice, is_current);
        let picker = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(picker) = picker.upgrade() {
                picker.pick(&choice);
            }
        });
        self.grid.append(&button);
    }

    /// A right click offers to take one of Telegram's list away, but not the one in use.
    fn add_removal(self: &Rc<Self>, button: &gtk::Button, choice: &Choice, is_current: bool) {
        let Choice::Telegram(background) = choice else {
            return;
        };
        let id = background.id;
        if id == 0 || background.is_default || is_current {
            return;
        }
        let click = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_SECONDARY)
            .build();
        let (picker, tile) = (Rc::downgrade(self), button.downgrade());
        click.connect_pressed(move |_, _, _, _| {
            let Some(tile) = tile.upgrade() else { return };
            let picker = picker.clone();
            confirm(
                &tile,
                &gettext("Delete Wallpaper?"),
                &gettext("It leaves this list on all your devices."),
                &gettext("_Delete"),
                move || {
                    if let Some(picker) = picker.upgrade() {
                        picker.remove(id);
                    }
                },
            );
        });
        button.add_controller(click);
    }

    fn remove(self: &Rc<Self>, id: i64) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            match call(functions::remove_installed_background(id, client_id())).await {
                Ok(()) => picker.load(),
                Err(error) => picker.toast(&error.to_string()),
            }
        });
    }

    fn pick(self: &Rc<Self>, choice: &Choice) {
        match choice {
            Choice::Pattern | Choice::None => self.apply(choice.clone(), None, false),
            Choice::Own => {
                let first = self.patterns.borrow().first().cloned();
                let own = Draft::new(first).background();
                let kind = own.r#type.clone();
                self.show_preview(Choice::Telegram(Box::new(own)), kind);
            }
            Choice::Telegram(background) => {
                self.show_preview(choice.clone(), background.r#type.clone());
            }
            Choice::File(_) => {
                let kind = BackgroundType::Wallpaper(BackgroundTypeWallpaper::default());
                self.show_preview(choice.clone(), kind);
            }
        }
    }

    fn pick_file(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Images")));
        for mime in ["image/jpeg", "image/png", "image/webp"] {
            filter.add_mime_type(mime);
        }
        let files = gtk::FileDialog::builder()
            .title(gettext("Select From File"))
            .default_filter(&filter)
            .modal(true)
            .build();
        let window = self.dialog.root().and_downcast::<gtk::Window>();
        let picker = self.clone();
        files.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|file| file.path()) {
                picker.pick(&Choice::File(path));
            }
        });
    }

    /// Two messages before the wallpaper, and what can be changed about it.
    fn show_preview(self: &Rc<Self>, choice: Choice, kind: BackgroundType) {
        let backdrop = Backdrop::new();
        let shown = match &choice {
            Choice::Telegram(background) => (**background).clone(),
            Choice::File(path) => from_file(path, kind.clone()),
            Choice::Pattern | Choice::None | Choice::Own => return,
        };
        backdrop.show(Some(Look {
            background: shown.clone(),
            dimming: 0,
        }));

        let messages = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::End)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(12)
            .build();
        messages.append(&bubble(&gettext("How does it look?"), false));
        messages.append(&bubble(&gettext("Click Apply to set the wallpaper"), true));
        let stage = gtk::Overlay::builder()
            .child(backdrop.widget())
            .vexpand(true)
            .build();
        stage.add_overlay(&messages);

        let options = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .visible(false)
            .build();
        let kind = Rc::new(RefCell::new(kind));
        let choice = Rc::new(RefCell::new(choice));
        if let Some(draft) = Draft::of(&shown) {
            let (kind, choice, backdrop) = (kind.clone(), choice.clone(), backdrop.clone());
            maker::add_controls(&options, draft, &self.patterns.borrow(), move |draft| {
                let background = draft.background();
                kind.replace(background.r#type.clone());
                choice.replace(Choice::Telegram(Box::new(background.clone())));
                backdrop.show(Some(Look {
                    background,
                    dimming: 0,
                }));
            });
            options.set_visible(true);
        }
        if let BackgroundType::Wallpaper(own) = &*kind.borrow() {
            let own = own.clone();
            let blur = adw::SwitchRow::builder()
                .title(gettext("Blurred"))
                .active(own.is_blurred)
                .build();
            let kind = kind.clone();
            blur.connect_active_notify(move |blur| {
                let changed = BackgroundType::Wallpaper(BackgroundTypeWallpaper {
                    is_blurred: blur.is_active(),
                    ..own
                });
                kind.replace(changed.clone());
                backdrop.show(Some(Look {
                    background: Background {
                        r#type: changed,
                        ..shown.clone()
                    },
                    dimming: 0,
                }));
            });
            options.append(&blur);
            options.set_visible(true);
        }
        let is_shared = Rc::new(Cell::new(false));
        if let Target::Chat {
            name,
            can_share: true,
            ..
        } = &self.target
        {
            let title = gettext("Also Set for {name}").replace("{name}", name);
            let share = adw::SwitchRow::builder()
                .title(title)
                .use_markup(false)
                .build();
            let is_shared = is_shared.clone();
            share.connect_active_notify(move |share| is_shared.set(share.is_active()));
            options.append(&share);
            options.set_visible(true);
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&stage);
        content.append(&options);
        let apply = gtk::Button::builder()
            .label(gettext("Apply"))
            .css_classes(["suggested-action"])
            .build();
        let picker = Rc::downgrade(self);
        apply.connect_clicked(move |button| {
            if let Some(picker) = picker.upgrade() {
                button.set_sensitive(false);
                let (kind, choice) = (kind.borrow().clone(), choice.borrow().clone());
                picker.apply(choice, Some(kind), is_shared.get());
            }
        });
        let title = gettext("Wallpaper Preview");
        self.navigation.push(&page(&title, &content, Some(&apply)));
    }

    fn apply(self: &Rc<Self>, choice: Choice, kind: Option<BackgroundType>, is_shared: bool) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            let result = match &picker.target {
                Target::AllChats => set_for_all(&choice, kind).await,
                Target::Chat { id, .. } => set_for_chat(*id, &choice, kind, is_shared).await,
            };
            match result {
                Ok(()) => {
                    (picker.on_changed)();
                    picker.dialog.close();
                }
                Err(error) => {
                    picker.navigation.pop();
                    picker.toast(&error.to_string());
                }
            }
        });
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }
}

async fn set_for_all(choice: &Choice, kind: Option<BackgroundType>) -> Result<(), TdError> {
    let is_dark = is_dark();
    match choice {
        Choice::None | Choice::Own => {}
        Choice::Pattern => {
            call(functions::delete_default_background(is_dark, client_id())).await?;
        }
        Choice::Telegram(_) | Choice::File(_) => {
            let request =
                functions::set_default_background(input_of(choice), kind, is_dark, client_id());
            call(request).await?;
        }
    }
    preferences::update(|preferences| {
        preferences.wallpaper = !matches!(choice, Choice::None);
    });
    Ok(())
}

async fn set_for_chat(
    chat_id: i64,
    choice: &Choice,
    kind: Option<BackgroundType>,
    is_shared: bool,
) -> Result<(), TdError> {
    if let Choice::None = choice {
        return call(functions::delete_chat_background(
            chat_id,
            false,
            client_id(),
        ))
        .await;
    }
    let request =
        functions::set_chat_background(chat_id, input_of(choice), kind, 0, !is_shared, client_id());
    call(request).await
}

/// `None` for plain colors, which are all in the type.
fn input_of(choice: &Choice) -> Option<InputBackground> {
    match choice {
        Choice::Telegram(background) if background.id != 0 => {
            Some(InputBackground::Remote(InputBackgroundRemote {
                background_id: background.id,
            }))
        }
        Choice::File(path) => Some(InputBackground::Local(InputBackgroundLocal {
            background: InputFile::Local(InputFileLocal {
                path: path.to_string_lossy().into_owned(),
            }),
        })),
        _ => None,
    }
}

fn plain_colors(colors: &[i32]) -> Background {
    let fill = match *colors {
        [color] => BackgroundFill::Solid(BackgroundFillSolid { color }),
        _ => BackgroundFill::FreeformGradient(BackgroundFillFreeformGradient {
            colors: colors.to_vec(),
        }),
    };
    Background {
        id: 0,
        is_default: false,
        is_dark: false,
        name: String::new(),
        document: None,
        r#type: BackgroundType::Fill(BackgroundTypeFill { fill }),
    }
}

fn from_file(path: &Path, r#type: BackgroundType) -> Background {
    let mut file = File::default();
    file.local.path = path.to_string_lossy().into_owned();
    file.local.is_downloading_completed = true;
    Background {
        id: 0,
        is_default: false,
        is_dark: false,
        name: String::new(),
        document: Some(Document {
            file_name: String::new(),
            mime_type: String::new(),
            minithumbnail: None,
            thumbnail: None,
            document: file,
        }),
        r#type,
    }
}

fn bubble(text: &str, is_own: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .build();
    label.set_css_classes(if is_own {
        &["wallpaper-bubble", "own"]
    } else {
        &["wallpaper-bubble"]
    });
    label.set_halign(if is_own {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
    label
}
