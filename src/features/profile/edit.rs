//! The dialog for the photo, name, description and username of the user, or of a group or
//! channel the user manages.

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::gtk::gdk_pixbuf::{InterpType, Pixbuf};
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{ChatType, CheckChatUsernameResult, InputChatPhoto, InputFile};
use tdlib_rs::functions;
use tdlib_rs::types::{InputChatPhotoStatic, InputFileLocal};

use super::rows::about_request;
use crate::components::avatar;
use crate::components::chat_tile::avatar_text;
use crate::libs::tdlib::{self, TdError, call};
use crate::libs::{paths, textures};
use crate::modules::permissions::is_channel;
use crate::modules::store::{Store, chat_photo};

/// Also in the cache: the files of photos about to be uploaded.
pub const DIRECTORY: &str = "profile-photo";
const AVATAR_SIZE: i32 = 96;
/// Telegram shows profile photos as squares of this side.
const PHOTO_SIDE: i32 = 640;
const JPEG_QUALITY: &str = "92";
/// No request for each typed letter.
const CHECK_DELAY: Duration = Duration::from_millis(500);

const NAME_MAX: i32 = 64;
const TITLE_MAX: i32 = 128;
const USERNAME_MAX: i32 = 32;
const DESCRIPTION_MAX: i32 = 255;
const DEFAULT_BIO_MAX: i64 = 70;

#[derive(Clone, Copy, PartialEq)]
enum Subject {
    Me { user_id: i64 },
    Group { chat_id: i64, supergroup_id: i64 },
}

/// What Telegram has now; a field is sent only when it differs.
#[derive(Clone, Default, PartialEq)]
struct Texts {
    /// The first name, or the title of a group.
    name: String,
    last_name: String,
    /// `None` until it is loaded, so that it can't be overwritten by accident.
    about: Option<String>,
    username: String,
}

#[derive(Clone, Copy, PartialEq)]
enum NameCheck {
    Unchanged,
    Pending,
    Free,
    Refused,
}

struct Editor {
    dialog: glib::WeakRef<adw::Dialog>,
    toasts: adw::ToastOverlay,
    save: gtk::Button,
    avatar: adw::Avatar,
    remove_photo: gtk::Button,
    name: adw::EntryRow,
    last_name: adw::EntryRow,
    bio: adw::EntryRow,
    description: gtk::TextView,
    username: adw::EntryRow,
    username_status: gtk::Label,
    subject: Subject,
    saved: RefCell<Texts>,
    photo: RefCell<PhotoChange>,
    check: Cell<NameCheck>,
    /// Bumped by every change of the username: late answers are dropped.
    check_generation: Cell<u64>,
    is_saving: Cell<bool>,
}

#[derive(Clone, Default)]
enum PhotoChange {
    #[default]
    None,
    New(PathBuf),
    Remove,
}

/// `on_saved` runs after each successful save, also a partial one.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &Store,
    chat_id: i64,
    on_saved: impl Fn() + 'static,
) {
    let me = store.my_user().filter(|user| user.id == chat_id);
    let chat = store.chats.get(&chat_id);
    let is_mine = me.is_some();
    let (subject, title, texts, photo) = match (me, chat) {
        (Some(user), _) => (
            Subject::Me { user_id: user.id },
            gettext("Edit Profile"),
            Texts {
                name: user.first_name.clone(),
                last_name: user.last_name.clone(),
                about: None,
                username: user
                    .usernames
                    .as_ref()
                    .map_or_else(String::new, |names| names.editable_username.clone()),
            },
            user.profile_photo.as_ref().map(|photo| &photo.small),
        ),
        (None, Some(chat)) => (
            Subject::Group {
                chat_id,
                supergroup_id: match &chat.r#type {
                    ChatType::Supergroup(t) => t.supergroup_id,
                    _ => 0,
                },
            },
            gettext("Edit"),
            Texts {
                name: chat.title.clone(),
                username: store
                    .usernames(chat)
                    .map_or_else(String::new, |names| names.editable_username.clone()),
                ..Texts::default()
            },
            chat_photo(chat),
        ),
        (None, None) => return,
    };
    let is_channel = chat.is_some_and(is_channel);
    let has_username = is_mine || chat.is_some_and(|chat| store.can_edit_username(chat));

    let entry = |title: String, max: i32| {
        adw::EntryRow::builder()
            .title(title)
            .max_length(max)
            .build()
    };
    let name = match (is_mine, is_channel) {
        (true, _) => entry(gettext("First Name"), NAME_MAX),
        (false, true) => entry(gettext("Channel Name"), TITLE_MAX),
        (false, false) => entry(gettext("Group Name"), TITLE_MAX),
    };
    let last_name = entry(gettext("Last Name"), NAME_MAX);
    let bio = entry(gettext("Bio"), DEFAULT_BIO_MAX as i32);
    let username = entry(gettext("Username"), USERNAME_MAX);
    name.set_text(&texts.name);
    last_name.set_text(&texts.last_name);
    username.set_text(&texts.username);

    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(420)
        .content_height(620)
        .build();

    let editor = Rc::new(Editor {
        dialog: dialog.downgrade(),
        toasts: adw::ToastOverlay::new(),
        save,
        avatar: adw::Avatar::builder()
            .size(AVATAR_SIZE)
            .show_initials(true)
            .text(avatar_text(&texts.name))
            .halign(gtk::Align::Center)
            .build(),
        remove_photo: gtk::Button::builder()
            .label(gettext("Remove Photo"))
            .css_classes(["flat", "destructive-action"])
            // The user's own photos are deleted one by one in the viewer.
            .visible(!is_mine && photo.is_some())
            .build(),
        name,
        last_name,
        bio,
        description: gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(12)
            .right_margin(12)
            .css_classes(["description-text"])
            .build(),
        username,
        username_status: gtk::Label::builder()
            .css_classes(["caption"])
            .xalign(0.0)
            .wrap(true)
            .margin_top(6)
            .margin_start(12)
            .visible(false)
            .build(),
        subject,
        saved: RefCell::new(texts),
        photo: RefCell::default(),
        check: Cell::new(NameCheck::Unchanged),
        check_generation: Cell::default(),
        is_saving: Cell::default(),
    });
    avatar::bind(&editor.avatar, &Rc::default(), photo);

    let page = adw::PreferencesPage::new();
    page.add(&editor.photo_group());
    page.add(&editor.text_group());
    if has_username {
        page.add(&editor.username_group(is_channel));
    }
    editor.toasts.set_child(Some(&page));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&editor.toasts));
    dialog.set_child(Some(&view));

    editor.connect(on_saved);
    let about = match (is_mine, chat) {
        (true, _) => about_request(&ChatType::Private(tdlib_rs::types::ChatTypePrivate {
            user_id: chat_id,
        })),
        (false, chat) => chat.and_then(|chat| about_request(&chat.r#type)),
    };
    if let Some((_, request)) = about {
        editor.load_about(request);
    }
    dialog.present(Some(parent));
}

impl Editor {
    fn photo_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let change = gtk::Button::builder()
            .label(gettext("Change Photo"))
            .css_classes(["flat"])
            .build();
        let editor = Rc::downgrade(self);
        change.connect_clicked(move |button| {
            if let Some(editor) = editor.upgrade() {
                editor.pick_photo(button);
            }
        });
        let editor = Rc::downgrade(self);
        self.remove_photo.connect_clicked(move |button| {
            if let Some(editor) = editor.upgrade() {
                button.set_visible(false);
                editor.photo.replace(PhotoChange::Remove);
                editor.avatar.set_custom_image(None::<&gtk::gdk::Paintable>);
                editor.refresh();
            }
        });

        let buttons = gtk::Box::builder().halign(gtk::Align::Center).build();
        buttons.append(&change);
        buttons.append(&self.remove_photo);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.append(&self.avatar);
        content.append(&buttons);
        let group = adw::PreferencesGroup::new();
        group.add(&content);
        group
    }

    fn text_group(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        group.add(&self.name);
        if let Subject::Me { .. } = self.subject {
            group.add(&self.last_name);
            self.bio.set_sensitive(false);
            group.add(&self.bio);
            return group;
        }

        let label = gettext("Description");
        self.description
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.description.set_sensitive(false);
        let hint = gtk::Label::builder()
            .label(&label)
            .css_classes(["dim-label"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(12)
            .margin_top(12)
            .can_target(false)
            .build();
        let shown = hint.clone();
        self.description
            .buffer()
            .connect_changed(move |buffer| shown.set_visible(buffer.char_count() == 0));
        let overlay = gtk::Overlay::builder().child(&self.description).build();
        overlay.add_overlay(&hint);
        let row = adw::PreferencesRow::builder()
            .activatable(false)
            .focusable(false)
            .child(&overlay)
            .build();
        group.add(&row);
        group
    }

    fn username_group(&self, is_channel: bool) -> adw::PreferencesGroup {
        let description = match (self.subject, is_channel) {
            (Subject::Me { .. }, _) => gettext(
                "People can find you by your username and write to you without your phone number.",
            ),
            (_, true) => gettext("Public channels can be found in search, anyone can join them."),
            (_, false) => gettext(
                "Public groups can be found in search, their chat history is available to everyone and anyone can join.",
            ),
        };
        let hint = gtk::Label::builder()
            .label(description)
            .css_classes(["caption", "dim-label"])
            .xalign(0.0)
            .wrap(true)
            .margin_top(6)
            .margin_start(12)
            .build();
        self.username.add_prefix(&gtk::Label::new(Some("@")));
        let group = adw::PreferencesGroup::new();
        group.add(&self.username);
        group.add(&self.username_status);
        group.add(&hint);
        group
    }

    /// The widgets' handlers hold the editor weakly; the dialog keeps it until it closes.
    fn connect(self: &Rc<Self>, on_saved: impl Fn() + 'static) {
        let refresh = {
            let editor = Rc::downgrade(self);
            move || {
                if let Some(editor) = editor.upgrade() {
                    editor.refresh();
                }
            }
        };
        for row in [&self.name, &self.last_name, &self.bio] {
            let refresh = refresh.clone();
            row.connect_changed(move |_| refresh());
        }
        self.description.buffer().connect_changed(move |buffer| {
            let mut end = buffer.end_iter();
            if buffer.char_count() > DESCRIPTION_MAX {
                buffer.delete(&mut buffer.iter_at_offset(DESCRIPTION_MAX), &mut end);
            }
            refresh();
        });
        let editor = Rc::downgrade(self);
        self.username.connect_changed(move |_| {
            if let Some(editor) = editor.upgrade() {
                editor.check_username();
                editor.refresh();
            }
        });

        let on_saved = Rc::new(on_saved);
        let editor = Rc::downgrade(self);
        self.save.connect_clicked(move |_| {
            if let Some(editor) = editor.upgrade() {
                editor.save(on_saved.clone());
            }
        });

        if let Some(dialog) = self.dialog.upgrade() {
            let editor = RefCell::new(Some(self.clone()));
            dialog.connect_closed(move |_| drop(editor.take()));
        }
    }

    fn load_about(
        self: &Rc<Self>,
        request: impl Future<Output = Option<tdlib_rs::types::FormattedText>> + 'static,
    ) {
        let editor = self.clone();
        relm4::spawn_local(async move {
            if let Subject::Me { .. } = editor.subject {
                let max = tdlib::option_integer("bio_length_max").await;
                editor
                    .bio
                    .set_max_length(max.unwrap_or(DEFAULT_BIO_MAX) as i32);
            }
            let Some(about) = request.await else {
                return;
            };
            editor.saved.borrow_mut().about = Some(about.text.clone());
            editor.bio.set_text(&about.text);
            editor.description.buffer().set_text(&about.text);
            editor.bio.set_sensitive(true);
            editor.description.set_sensitive(true);
        });
    }

    fn typed(&self) -> Texts {
        let saved = self.saved.borrow();
        let about = match self.subject {
            Subject::Me { .. } => self.bio.text().trim().to_owned(),
            Subject::Group { .. } => {
                let buffer = self.description.buffer();
                let (start, end) = buffer.bounds();
                buffer.text(&start, &end, false).trim().to_owned()
            }
        };
        Texts {
            name: self.name.text().trim().to_owned(),
            last_name: self.last_name.text().trim().to_owned(),
            about: saved.about.as_ref().map(|_| about),
            username: self
                .username
                .text()
                .trim()
                .trim_start_matches('@')
                .to_owned(),
        }
    }

    fn refresh(&self) {
        let typed = self.typed();
        let has_photo = !matches!(*self.photo.borrow(), PhotoChange::None);
        let is_changed = has_photo || typed != *self.saved.borrow();
        let is_name_ok = !matches!(self.check.get(), NameCheck::Pending | NameCheck::Refused);
        self.save.set_sensitive(
            is_changed && is_name_ok && !typed.name.is_empty() && !self.is_saving.get(),
        );
    }

    fn check_username(self: &Rc<Self>) {
        let generation = self.check_generation.get() + 1;
        self.check_generation.set(generation);
        let username = self.typed().username;
        // An empty one takes the username away.
        if username.is_empty() || username == self.saved.borrow().username {
            self.show_check(NameCheck::Unchanged, "");
            return;
        }

        self.show_check(NameCheck::Pending, "");
        let editor = self.clone();
        relm4::spawn_local(async move {
            glib::timeout_future(CHECK_DELAY).await;
            if editor.check_generation.get() != generation {
                return;
            }
            let chat_id = match editor.subject {
                Subject::Me { user_id } => user_id,
                Subject::Group { chat_id, .. } => chat_id,
            };
            let result = call(functions::check_chat_username(
                chat_id,
                username.clone(),
                tdlib::client_id(),
            ))
            .await;
            if editor.check_generation.get() != generation {
                return;
            }

            let (check, text) = match result {
                Ok(CheckChatUsernameResult::Ok) => (
                    NameCheck::Free,
                    gettext("{name} is available").replace("{name}", &format!("@{username}")),
                ),
                Ok(CheckChatUsernameResult::UsernameInvalid) => (
                    NameCheck::Refused,
                    gettext(
                        "This username is invalid. Use at least 5 letters a–z, digits and underscores.",
                    ),
                ),
                Ok(
                    CheckChatUsernameResult::UsernameOccupied
                    | CheckChatUsernameResult::UsernamePurchasable,
                ) => (
                    NameCheck::Refused,
                    gettext("This username is already taken."),
                ),
                Ok(CheckChatUsernameResult::PublicChatsTooMany) => (
                    NameCheck::Refused,
                    gettext("You have too many public groups and channels."),
                ),
                Ok(CheckChatUsernameResult::PublicGroupsUnavailable) => {
                    (NameCheck::Refused, gettext("You can't have public groups."))
                }
                Err(error) => (NameCheck::Refused, error.to_string()),
            };
            editor.show_check(check, &text);
            editor.refresh();
        });
    }

    fn show_check(&self, check: NameCheck, text: &str) {
        self.check.set(check);
        self.username_status.set_label(text);
        self.username_status.set_visible(!text.is_empty());
        self.username_status.set_css_classes(&[
            "caption",
            if check == NameCheck::Free {
                "success"
            } else {
                "error"
            },
        ]);
    }

    fn pick_photo(self: &Rc<Self>, button: &gtk::Button) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Images")));
        for mime in ["image/jpeg", "image/png", "image/webp"] {
            filter.add_mime_type(mime);
        }
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Change Photo"))
            .default_filter(&filter)
            .modal(true)
            .build();
        let window = button.root().and_downcast::<gtk::Window>();
        let editor = self.clone();
        dialog.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
            if let Some(path) = result.ok().and_then(|file| file.path()) {
                editor.use_photo(path);
            }
        });
    }

    fn use_photo(self: &Rc<Self>, path: PathBuf) {
        let editor = self.clone();
        relm4::spawn_local(async move {
            let square = gio::spawn_blocking(move || square_jpeg(&path)).await;
            let Ok(Some(path)) = square else {
                let error = gettext("Could not open the image");
                editor.toasts.add_toast(adw::Toast::new(&error));
                return;
            };
            let side = 2 * AVATAR_SIZE;
            let shown = textures::decode_file(path.to_string_lossy().into_owned(), (side, side));
            editor.avatar.set_custom_image(shown.await.as_ref());
            editor.photo.replace(PhotoChange::New(path));
            editor
                .remove_photo
                .set_visible(matches!(editor.subject, Subject::Group { .. }));
            editor.refresh();
        });
    }

    fn save(self: &Rc<Self>, on_saved: Rc<impl Fn() + 'static>) {
        self.is_saving.set(true);
        self.refresh();
        let editor = self.clone();
        relm4::spawn_local(async move {
            let result = editor.send().await;
            editor.is_saving.set(false);
            editor.refresh();
            on_saved();
            match result {
                Ok(()) => {
                    if let Some(dialog) = editor.dialog.upgrade() {
                        dialog.close();
                    }
                }
                Err(error) => {
                    let text = glib::markup_escape_text(&error.to_string());
                    editor.toasts.add_toast(adw::Toast::new(&text));
                }
            }
        });
    }

    /// Sends what changed. What was accepted before an error isn't sent again.
    async fn send(&self) -> Result<(), TdError> {
        let client_id = tdlib::client_id();
        let (typed, saved) = (self.typed(), self.saved.borrow().clone());

        if (&typed.name, &typed.last_name) != (&saved.name, &saved.last_name) {
            let (name, last_name) = (typed.name.clone(), typed.last_name.clone());
            match self.subject {
                Subject::Me { .. } => call(functions::set_name(name, last_name, client_id)).await?,
                Subject::Group { chat_id, .. } => {
                    call(functions::set_chat_title(chat_id, name, client_id)).await?;
                }
            }
            let mut saved = self.saved.borrow_mut();
            (saved.name, saved.last_name) = (typed.name, typed.last_name);
        }
        if let Some(about) = typed
            .about
            .filter(|about| saved.about.as_ref() != Some(about))
        {
            match self.subject {
                Subject::Me { .. } => call(functions::set_bio(about.clone(), client_id)).await?,
                Subject::Group { chat_id, .. } => {
                    let set = functions::set_chat_description(chat_id, about.clone(), client_id);
                    call(set).await?;
                }
            }
            self.saved.borrow_mut().about = Some(about);
        }
        if typed.username != saved.username {
            let username = typed.username.clone();
            match self.subject {
                Subject::Me { .. } => call(functions::set_username(username, client_id)).await?,
                Subject::Group { supergroup_id, .. } => {
                    let set =
                        functions::set_supergroup_username(supergroup_id, username, client_id);
                    call(set).await?;
                }
            }
            self.saved.borrow_mut().username = typed.username;
        }
        self.send_photo().await
    }

    async fn send_photo(&self) -> Result<(), TdError> {
        let change = self.photo.borrow().clone();
        let photo = match change {
            PhotoChange::None => return Ok(()),
            PhotoChange::Remove => None,
            PhotoChange::New(path) => Some(InputChatPhoto::Static(InputChatPhotoStatic {
                photo: InputFile::Local(InputFileLocal {
                    path: path.to_string_lossy().into_owned(),
                }),
            })),
        };
        let client_id = tdlib::client_id();
        match (self.subject, photo) {
            (Subject::Me { .. }, Some(photo)) => {
                call(functions::set_profile_photo(photo, false, client_id)).await?;
            }
            (Subject::Me { .. }, None) => {}
            (Subject::Group { chat_id, .. }, photo) => {
                call(functions::set_chat_photo(chat_id, photo, client_id)).await?;
            }
        }
        self.photo.replace(PhotoChange::None);
        Ok(())
    }
}

/// The middle of the picture as a JPEG file, the only format TDLib takes here.
fn square_jpeg(path: &PathBuf) -> Option<PathBuf> {
    let picture = Pixbuf::from_file(path).ok()?;
    let picture = picture.apply_embedded_orientation().unwrap_or(picture);
    let side = picture.width().min(picture.height());
    let (x, y) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
    let square = picture.new_subpixbuf(x, y, side, side).scale_simple(
        PHOTO_SIDE,
        PHOTO_SIDE,
        InterpType::Bilinear,
    )?;
    // JPEG has no transparency.
    let opaque = if square.has_alpha() {
        square.composite_color_simple(
            PHOTO_SIDE,
            PHOTO_SIDE,
            InterpType::Nearest,
            255,
            PHOTO_SIDE,
            0xffffff,
            0xffffff,
        )?
    } else {
        square
    };
    let path = paths::new_cache_file(DIRECTORY, "jpg").ok()?;
    opaque
        .savev(&path, "jpeg", &[("quality", JPEG_QUALITY)])
        .ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use relm4::gtk::gdk_pixbuf::Colorspace;

    #[test]
    fn a_wide_transparent_picture_becomes_a_white_square() {
        let source = glib::tmp_dir().join("ggram-wide.png");
        let picture = Pixbuf::new(Colorspace::Rgb, true, 8, 900, 300).unwrap();
        picture.fill(0);
        picture.savev(&source, "png", &[]).unwrap();

        let square = square_jpeg(&source).unwrap();
        let (format, width, height) = Pixbuf::file_info(&square).unwrap();
        let first = Pixbuf::from_file(&square).unwrap().read_pixel_bytes()[0];
        std::fs::remove_file(source).unwrap();
        std::fs::remove_file(square).unwrap();

        assert_eq!(format.name().as_deref(), Some("jpeg"));
        assert_eq!((width, height, first), (PHOTO_SIDE, PHOTO_SIDE, 255));
    }
}
