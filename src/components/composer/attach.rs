use gettextrs::gettext;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::gdk_pixbuf::Pixbuf;
use relm4::gtk::{self, gio};
use tdlib_rs::enums::{InputFile, InputMessageContent};
use tdlib_rs::types::{
    Contact, FormattedText, InputDocument, InputFileLocal, InputMessageContact,
    InputMessageDocument, InputMessagePhoto, InputPhoto,
};

use crate::features::contacts::picker;
use crate::modules::store::{SharedStore, user_name};

const PHOTO_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// TDLib's largest album.
pub const ALBUM_MAX: usize = 10;

/// The picked files, as the preview sends them.
#[derive(Debug)]
pub struct Attachments {
    pub images: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    pub caption: FormattedText,
    /// Images go as photos (Telegram compresses them) rather than as documents.
    pub as_photos: bool,
    /// Images go together, in albums of up to `ALBUM_MAX`.
    pub is_grouped: bool,
    /// Photos stay blurred until a click.
    pub is_hidden: bool,
}

impl Attachments {
    /// The contents of each message or album in order; the first one carries the caption.
    pub fn into_messages(
        self,
        mut caption: Option<FormattedText>,
    ) -> Vec<Vec<InputMessageContent>> {
        let album = if self.is_grouped { ALBUM_MAX } else { 1 };
        let mut messages: Vec<Vec<InputMessageContent>> = Vec::new();
        for images in self.images.chunks(album) {
            let is_album = images.len() > 1;
            messages.push(
                images
                    .iter()
                    .map(|path| {
                        let content = file_content(path, caption.take(), self.as_photos, is_album);
                        if self.is_hidden {
                            hidden(content)
                        } else {
                            content
                        }
                    })
                    .collect(),
            );
        }
        for path in &self.files {
            messages.push(vec![file_content(path, caption.take(), false, false)]);
        }
        messages
    }
}

pub fn pick_files(parent: &impl IsA<gtk::Widget>, on_pick: impl FnOnce(Vec<PathBuf>) + 'static) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Add Files"))
        .modal(true)
        .build();

    dialog.open_multiple(window.as_ref(), gio::Cancellable::NONE, move |result| {
        let Ok(files) = result else { return };
        let files = files.iter::<gio::File>().flatten();
        let paths: Vec<_> = files.filter_map(|file| file.path()).collect();
        if !paths.is_empty() {
            on_pick(paths);
        }
    });
}

pub fn file_content(
    path: &Path,
    caption: Option<FormattedText>,
    as_photo: bool,
    is_album: bool,
) -> InputMessageContent {
    let file = InputFile::Local(InputFileLocal {
        path: path.to_string_lossy().into_owned(),
    });

    if !as_photo {
        return InputMessageContent::InputMessageDocument(InputMessageDocument {
            document: InputDocument {
                document: file,
                thumbnail: None,
                // An album holds one type only.
                disable_content_type_detection: is_album,
            },
            caption,
        });
    }
    // Without its size every app would have to guess the shape of the photo.
    let (width, height) =
        Pixbuf::file_info(path).map_or((0, 0), |(_, width, height)| (width, height));
    InputMessageContent::InputMessagePhoto(InputMessagePhoto {
        photo: InputPhoto {
            photo: file,
            thumbnail: None,
            video: None,
            added_sticker_file_ids: Vec::new(),
            width,
            height,
        },
        caption,
        show_caption_above_media: false,
        self_destruct_type: None,
        has_spoiler: false,
    })
}

fn hidden(content: InputMessageContent) -> InputMessageContent {
    match content {
        InputMessageContent::InputMessagePhoto(photo) => {
            InputMessageContent::InputMessagePhoto(InputMessagePhoto {
                has_spoiler: true,
                ..photo
            })
        }
        other => other,
    }
}

pub fn is_photo(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            PHOTO_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        })
}

/// Asks for a contact, then whether to send it.
pub fn pick_contact(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    on_send: impl Fn(InputMessageContent) + 'static,
) {
    let (root, users, on_send) = (
        parent.clone().upcast::<gtk::Widget>(),
        store.clone(),
        Rc::new(on_send),
    );
    picker::pick_one(parent, store, &gettext("Send Contact"), move |user_id| {
        let users = users.borrow();
        let Some(user) = users.users.get(&user_id) else {
            return;
        };
        let contact = Contact {
            phone_number: user.phone_number.clone(),
            first_name: user.first_name.clone(),
            last_name: user.last_name.clone(),
            vcard: String::new(),
            user_id,
        };

        let dialog = adw::AlertDialog::new(
            Some(&gettext("Send Contact?")),
            Some(
                &gettext("{name}'s name and phone number will be sent to this chat")
                    .replace("{name}", &user_name(user)),
            ),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("send", &gettext("_Send"))]);
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("send"));
        dialog.set_close_response("cancel");
        let on_send = on_send.clone();
        dialog.connect_response(Some("send"), move |_, _| {
            on_send(InputMessageContent::InputMessageContact(
                InputMessageContact {
                    contact: contact.clone(),
                },
            ));
        });
        dialog.present(Some(&root));
    });
}
