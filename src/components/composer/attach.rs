use gettextrs::gettext;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::gdk_pixbuf::Pixbuf;
use relm4::gtk::{self, gio};
use tdlib_rs::enums::{InputFile, InputMessageContent};
use tdlib_rs::types::{
    Contact, Error, FormattedText, InputAnimation, InputDocument, InputFileLocal,
    InputMessageAnimation, InputMessageContact, InputMessageDocument, InputMessagePhoto,
    InputMessageVideo, InputPhoto, InputThumbnail, InputVideo,
};

use crate::features::contacts::picker;
use crate::libs::video_clip::VideoClip;
use crate::modules::store::{SharedStore, user_name};

const PHOTO_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Telegram plays these by itself; the others stay files.
const VIDEO_EXTENSIONS: [&str; 3] = ["mp4", "m4v", "mov"];

/// TDLib's largest album.
pub const ALBUM_MAX: usize = 10;

#[derive(Debug)]
pub struct Medium {
    pub path: PathBuf,
    /// A video that plays silently in a loop, without controls.
    pub is_gif: bool,
    /// The files of the stickers on a photo: Telegram offers their sets to who sees it.
    pub stickers: Vec<i32>,
}

/// The picked files, as the preview sends them.
#[derive(Debug)]
pub struct Attachments {
    /// Photos and videos.
    pub media: Vec<Medium>,
    pub files: Vec<PathBuf>,
    pub caption: FormattedText,
    /// They go as such, not as documents. Telegram compresses the photos.
    pub as_media: bool,
    /// They go together, in albums of up to `ALBUM_MAX`.
    pub is_grouped: bool,
    /// They stay blurred until a click.
    pub is_hidden: bool,
    pub is_text_above: bool,
    /// Goes with the first message.
    pub effect_id: i64,
}

impl Attachments {
    /// The contents of each message or album in order; the first one carries the caption. Reads
    /// the videos, which takes a moment.
    pub fn into_messages(
        self,
        mut caption: Option<FormattedText>,
    ) -> Vec<Vec<InputMessageContent>> {
        let album = if self.is_grouped { ALBUM_MAX } else { 1 };
        let mut files = Vec::new();
        let mut contents = Vec::new();
        // An album can't hold them.
        let mut gifs = Vec::new();
        let is_album = self.is_grouped && self.media.len() > 1;
        for medium in self.media {
            let Medium {
                path,
                is_gif,
                stickers,
            } = medium;
            if !self.as_media {
                contents.push(document(&path, is_album));
                continue;
            }
            let content = if is_gif {
                gif_content(&path)
            } else {
                media_content(&path, &stickers)
            };
            let Some(content) = content else {
                files.push(path);
                continue;
            };
            let mut content = content;
            if self.is_hidden {
                hide(&mut content);
            }
            // Telegram wants the same for all of an album.
            put_text_above(&mut content, self.is_text_above);
            if is_gif {
                gifs.push(vec![content]);
            } else {
                contents.push(content);
            }
        }
        files.extend(self.files);

        let mut messages: Vec<Vec<InputMessageContent>> = Vec::new();
        let mut contents = contents.into_iter().peekable();
        while contents.peek().is_some() {
            messages.push(contents.by_ref().take(album).collect());
        }
        messages.extend(gifs);
        messages.extend(files.iter().map(|path| vec![document(path, false)]));
        if let Some(first) = messages.first_mut().and_then(|message| message.first_mut()) {
            set_caption(first, caption.take());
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

/// A photo or a video if `as_media` and it is one, else a document.
pub fn file_content(
    path: &Path,
    caption: Option<FormattedText>,
    is_text_above: bool,
    as_media: bool,
) -> InputMessageContent {
    let media = as_media.then(|| media_content(path, &[])).flatten();
    let mut content = media.unwrap_or_else(|| document(path, false));
    set_caption(&mut content, caption);
    put_text_above(&mut content, is_text_above);
    content
}

fn set_caption(content: &mut InputMessageContent, caption: Option<FormattedText>) {
    match content {
        InputMessageContent::InputMessageDocument(it) => it.caption = caption,
        InputMessageContent::InputMessagePhoto(it) => it.caption = caption,
        InputMessageContent::InputMessageVideo(it) => it.caption = caption,
        InputMessageContent::InputMessageAnimation(it) => it.caption = caption,
        _ => {}
    }
}

/// Reading the files went wrong in a way that nobody foresaw.
pub fn unreadable() -> Error {
    Error {
        code: 0,
        message: gettext("Can't read the files"),
    }
}

fn local(path: &Path) -> InputFile {
    InputFile::Local(InputFileLocal {
        path: path.to_string_lossy().into_owned(),
    })
}

fn document(path: &Path, is_album: bool) -> InputMessageContent {
    InputMessageContent::InputMessageDocument(InputMessageDocument {
        document: InputDocument {
            document: local(path),
            thumbnail: None,
            // An album holds one type only.
            disable_content_type_detection: is_album,
        },
        caption: None,
    })
}

fn media_content(path: &Path, stickers: &[i32]) -> Option<InputMessageContent> {
    if is_video(path) {
        return video_content(path);
    }
    // Without its size every app would have to guess the shape of the photo.
    let (width, height) =
        Pixbuf::file_info(path).map_or((0, 0), |(_, width, height)| (width, height));
    Some(InputMessageContent::InputMessagePhoto(InputMessagePhoto {
        photo: InputPhoto {
            photo: local(path),
            thumbnail: None,
            video: None,
            added_sticker_file_ids: stickers.to_vec(),
            width,
            height,
        },
        caption: None,
        show_caption_above_media: false,
        self_destruct_type: None,
        has_spoiler: false,
    }))
}

/// `None` if the file can't be played here: it goes as it is then.
fn video_content(path: &Path) -> Option<InputMessageContent> {
    let clip = VideoClip::read(path)?;
    let thumbnail = thumbnail(&clip);
    Some(InputMessageContent::InputMessageVideo(InputMessageVideo {
        video: InputVideo {
            video: local(path),
            thumbnail,
            cover: None,
            start_timestamp: 0,
            added_sticker_file_ids: Vec::new(),
            duration: clip.seconds,
            width: clip.first.width,
            height: clip.first.height,
            supports_streaming: true,
        },
        caption: None,
        show_caption_above_media: false,
        self_destruct_type: None,
        has_spoiler: false,
    }))
}

fn thumbnail(clip: &VideoClip) -> Option<InputThumbnail> {
    clip.picture().map(|picture| InputThumbnail {
        thumbnail: local(&picture.path),
        width: picture.width,
        height: picture.height,
    })
}

/// The video has to be silent already.
fn gif_content(path: &Path) -> Option<InputMessageContent> {
    let clip = VideoClip::read(path)?;
    let animation = InputAnimation {
        animation: local(path),
        thumbnail: thumbnail(&clip),
        added_sticker_file_ids: Vec::new(),
        duration: clip.seconds,
        width: clip.first.width,
        height: clip.first.height,
    };
    Some(InputMessageContent::InputMessageAnimation(
        InputMessageAnimation {
            animation,
            caption: None,
            show_caption_above_media: false,
            has_spoiler: false,
        },
    ))
}

fn hide(content: &mut InputMessageContent) {
    match content {
        InputMessageContent::InputMessagePhoto(it) => it.has_spoiler = true,
        InputMessageContent::InputMessageVideo(it) => it.has_spoiler = true,
        InputMessageContent::InputMessageAnimation(it) => it.has_spoiler = true,
        _ => {}
    }
}

fn put_text_above(content: &mut InputMessageContent, is_above: bool) {
    match content {
        InputMessageContent::InputMessagePhoto(it) => it.show_caption_above_media = is_above,
        InputMessageContent::InputMessageVideo(it) => it.show_caption_above_media = is_above,
        InputMessageContent::InputMessageAnimation(it) => it.show_caption_above_media = is_above,
        _ => {}
    }
}

pub fn is_photo(path: &Path) -> bool {
    has_extension(path, &PHOTO_EXTENSIONS)
}

pub fn is_video(path: &Path) -> bool {
    has_extension(path, &VIDEO_EXTENSIONS)
}

fn has_extension(path: &Path, known: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| known.contains(&extension.to_ascii_lowercase().as_str()))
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
