//! Everything here runs on the main thread except the image decode, which runs on GIO's
//! blocking pool. A texture is always decoded to exactly the size the row reserves, so a
//! thumbnail swapped for the real image never changes a row's size.

pub mod animation;
pub mod automatic;
pub mod cut;
pub mod downloads;
pub mod paid;
pub mod photos;
pub mod playback;
pub mod save;
mod sizes;
pub mod song_cover;
pub mod viewer;

use gettextrs::{gettext, ngettext};
use relm4::gtk::gdk_pixbuf::Pixbuf;
use relm4::gtk::prelude::{Cast, IsA, PaintableExt, SnapshotExt};
use relm4::gtk::{self, gdk, gio, glib, graphene};
use tdlib_rs::enums::{MessageContent, StickerFormat};
use tdlib_rs::types::{
    Animation, Audio, Document, File, FormattedText, Message, Photo, Sticker, Video, VideoNote,
    VoiceNote,
};

use crate::components::custom_emoji;
use crate::features::player;
use crate::libs::animation::Format;
use crate::libs::format::{format_duration, format_file_size};
use crate::libs::textures::{self, TextureCache};
use crate::libs::turns::{self, Load};
use crate::modules::message_body::{self, MessageBody};
use downloads::{download_now, latest};
pub use sizes::VIDEO_NOTE_SIZE;
pub use sizes::photo_size_for;
use sizes::{STICKER_MAX, media_size, natural_size, photo_covering};
pub use sizes::{captioned_width, fit_box};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
    Animation,
    VideoNote,
    Sticker,
    Document,
    Audio,
    VoiceNote,
    /// A video on a web site: there is only its picture.
    Embed,
    /// A photo or video that isn't bought: there is only a tiny blurred picture.
    Locked,
}

impl MediaKind {
    /// Shown as a picture with overlays; the others are cards.
    pub fn is_visual(self) -> bool {
        !matches!(self, Self::Document | Self::Audio | Self::VoiceNote)
    }
}

/// The media of a message, as plain data a row can keep. Files are snapshots: the live
/// state comes from [`latest`].
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub kind: MediaKind,
    /// Size of the picture, final before anything is downloaded.
    pub size: (i32, i32),
    /// The size of the original, or one of its shape.
    pub natural: (i32, i32),
    /// The file the user opens: the biggest photo, the video, the document.
    pub file: File,
    /// The file the picture shows: a photo size, a video thumbnail, a sticker, an album cover.
    pub image: Option<File>,
    /// Decoded minithumbnail (a tiny JPEG), the placeholder until `image` is local.
    pub mini: Option<Vec<u8>>,
    pub duration: i32,
    pub title: String,
    /// Who performs a song; `title` names them too.
    pub artist: String,
    pub detail: String,
    pub waveform: Vec<u8>,
    /// How `file` plays in place of `image`.
    pub motion: Option<Format>,
    /// The set of a sticker, or 0.
    pub sticker_set: i64,
    /// Blurred until a click.
    pub is_hidden: bool,
    /// Shown over the picture, beside the length of a video.
    pub badge: String,
}

impl Media {
    fn hidden_if(self, is_hidden: bool) -> Self {
        Self { is_hidden, ..self }
    }

    /// The picture for a small preview of the message.
    pub fn into_preview(self) -> Option<Preview> {
        let has_preview = match self.kind {
            MediaKind::Sticker => false,
            // The album cover.
            MediaKind::Audio => true,
            kind => kind.is_visual() && !self.is_hidden,
        };
        let is_round = self.kind == MediaKind::VideoNote;
        let file = self.image.filter(|_| has_preview)?;
        Some(Preview { file, is_round })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub file: File,
    /// Of a round video message.
    pub is_round: bool,
}

/// What the last message of a chat shows in the chat list.
#[derive(Clone, Debug)]
pub struct ListPicture {
    pub file: Option<File>,
    /// Shown until the file is there.
    pub mini: Option<Vec<u8>>,
    pub size: (i32, i32),
    pub is_round: bool,
    pub is_video: bool,
}

/// The state of a file changes, its picture doesn't.
impl PartialEq for ListPicture {
    fn eq(&self, other: &Self) -> bool {
        let id = |it: &Self| it.file.as_ref().map(|file| file.id);
        id(self) == id(other)
            && self.mini == other.mini
            && (self.size, self.is_round, self.is_video)
                == (other.size, other.is_round, other.is_video)
    }
}

/// Sharp on a song's button on a screen with twice the pixels.
const COVER_WIDTH: i32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaState {
    Download,
    Active,
    Open,
}

pub fn media_state(file: &File) -> MediaState {
    if file.local.is_downloading_completed {
        MediaState::Open
    } else if file.local.is_downloading_active || file.remote.is_uploading_active {
        MediaState::Active
    } else {
        MediaState::Download
    }
}

pub fn progress(file: &File) -> f64 {
    let total = file.size.max(file.expected_size);
    if total <= 0 {
        return 0.0;
    }

    let done = if file.remote.is_uploading_active {
        file.remote.uploaded_size
    } else {
        file.local.downloaded_size
    };
    (done as f64 / total as f64).clamp(0.0, 1.0)
}

pub fn media_of(content: &MessageContent) -> Option<Media> {
    match content {
        MessageContent::MessagePhoto(m) => {
            photo_media(&m.photo).map(|media| media.hidden_if(m.has_spoiler || m.is_secret))
        }
        MessageContent::MessageVideo(m) => {
            Some(video_media(&m.video).hidden_if(m.has_spoiler || m.is_secret))
        }
        MessageContent::MessageAnimation(m) => {
            Some(animation_media(&m.animation).hidden_if(m.has_spoiler || m.is_secret))
        }
        MessageContent::MessageVideoNote(m) => Some(video_note_media(&m.video_note)),
        MessageContent::MessageSticker(m) => Some(sticker_media(&m.sticker, STICKER_MAX)),
        MessageContent::MessageDocument(m) => Some(document_media(&m.document)),
        MessageContent::MessageAudio(m) => Some(audio_media(&m.audio)),
        MessageContent::MessageVoiceNote(m) => Some(voice_media(&m.voice_note)),
        MessageContent::MessagePaidMedia(_) => {
            let first = paid::media_in(content).into_iter().next();
            first.filter(|media| media.kind != MediaKind::Locked)
        }
        _ => None,
    }
}

pub fn photo_media(photo: &Photo) -> Option<Media> {
    let biggest = photo.sizes.last()?;
    let natural = natural_size(&photo.sizes, photo.minithumbnail.as_ref());
    let size = media_size(natural.0, natural.1);
    let shown = photo_size_for(&photo.sizes, size.0)?;
    Some(Media {
        natural,
        image: Some(shown.photo.clone()),
        mini: mini(photo.minithumbnail.as_ref()),
        ..base(MediaKind::Photo, size, &biggest.photo)
    })
}

pub fn video_media(video: &Video) -> Media {
    Media {
        image: video.thumbnail.as_ref().map(|t| t.file.clone()),
        mini: mini(video.minithumbnail.as_ref()),
        duration: video.duration,
        title: video.file_name.clone(),
        detail: format_file_size(video.video.size),
        motion: (video.mime_type == "video/mp4").then_some(Format::Mp4),
        ..base(
            MediaKind::Video,
            media_size(video.width, video.height),
            &video.video,
        )
    }
}

pub fn video_note_media(note: &VideoNote) -> Media {
    Media {
        image: note.thumbnail.as_ref().map(|t| t.file.clone()),
        mini: mini(note.minithumbnail.as_ref()),
        duration: note.duration,
        motion: Some(Format::Mp4),
        ..base(
            MediaKind::VideoNote,
            (VIDEO_NOTE_SIZE, VIDEO_NOTE_SIZE),
            &note.video,
        )
    }
}

pub fn document_media(document: &Document) -> Media {
    Media {
        title: document.file_name.clone(),
        detail: format_file_size(document.document.size),
        ..base(MediaKind::Document, (0, 0), &document.document)
    }
}

pub fn audio_media(audio: &Audio) -> Media {
    Media {
        duration: audio.duration,
        title: message_body::song_name(audio),
        artist: audio.performer.clone(),
        image: album_cover(audio),
        detail: format!(
            "{}, {}",
            format_duration(audio.duration),
            format_file_size(audio.audio.size)
        ),
        ..base(MediaKind::Audio, (0, 0), &audio.audio)
    }
}

/// The cover the sender's app added, else the one Telegram knows for the song.
fn album_cover(audio: &Audio) -> Option<File> {
    let known = &audio.external_album_covers;
    audio
        .album_cover_thumbnail
        .as_ref()
        .or_else(|| {
            known
                .iter()
                .filter(|cover| cover.width >= COVER_WIDTH)
                .min_by_key(|cover| cover.width)
        })
        .or_else(|| known.iter().max_by_key(|cover| cover.width))
        .map(|cover| cover.file.clone())
}

pub fn voice_media(note: &VoiceNote) -> Media {
    Media {
        duration: note.duration,
        title: gettext("Voice message"),
        detail: format_duration(note.duration),
        waveform: decode_waveform(&note.waveform),
        ..base(MediaKind::VoiceNote, (0, 0), &note.voice)
    }
}

/// The button of a file, a song, a voice or video message, and of a video that isn't local yet.
/// `origin` is the message it is in, whose neighbours play next. Returns whether the picture is
/// ready for the viewer instead.
pub fn press_button(
    media: &Media,
    origin: Option<player::Origin>,
    parent: &impl IsA<gtk::Widget>,
) -> bool {
    let file = latest(&media.file);
    let is_sound = matches!(
        media.kind,
        MediaKind::Audio | MediaKind::VoiceNote | MediaKind::VideoNote
    );
    // A sound that isn't local yet downloads first, then plays.
    if is_sound && (media_state(&file) != MediaState::Active || player::is_loading(&file)) {
        player::press(media, origin);
        return false;
    }
    match media_state(&file) {
        MediaState::Download => downloads::download(&media.file),
        MediaState::Active => downloads::cancel(&media.file),
        MediaState::Open => match media.kind {
            MediaKind::Document => playback::open_file(parent, &file.local.path),
            _ => return true,
        },
    }
    false
}

pub fn animation_media(animation: &Animation) -> Media {
    Media {
        image: animation.thumbnail.as_ref().map(|t| t.file.clone()),
        mini: mini(animation.minithumbnail.as_ref()),
        duration: animation.duration,
        title: animation.file_name.clone(),
        detail: format_file_size(animation.animation.size),
        // Others are real GIF files.
        motion: (animation.mime_type == "video/mp4").then_some(Format::Mp4),
        ..base(
            MediaKind::Animation,
            media_size(animation.width, animation.height),
            &animation.animation,
        )
    }
}

/// `side` is the longest side of the shown picture.
pub fn sticker_media(sticker: &Sticker, side: i32) -> Media {
    // Animated stickers show their thumbnail until the first frame.
    let image = match sticker.format {
        StickerFormat::Webp => Some(sticker.sticker.clone()),
        _ => sticker.thumbnail.as_ref().map(|t| t.file.clone()),
    };
    Media {
        image,
        motion: motion_of(&sticker.format),
        sticker_set: sticker.set_id,
        ..base(
            MediaKind::Sticker,
            fit_box(sticker.width, sticker.height, side),
            &sticker.sticker,
        )
    }
}

fn motion_of(format: &StickerFormat) -> Option<Format> {
    match format {
        StickerFormat::Webp => None,
        StickerFormat::Tgs => Some(Format::Lottie),
        StickerFormat::Webm => Some(Format::Webm),
    }
}

fn base(kind: MediaKind, size: (i32, i32), file: &File) -> Media {
    Media {
        kind,
        size,
        natural: size,
        file: file.clone(),
        image: None,
        mini: None,
        duration: 0,
        artist: String::new(),
        title: String::new(),
        detail: String::new(),
        waveform: Vec::new(),
        motion: None,
        sticker_set: 0,
        is_hidden: false,
        badge: String::new(),
    }
}

/// The text of a message in a list. A photo or video with a caption is only its caption there.
pub fn preview_text(message: &Message) -> FormattedText {
    let body = MessageBody::of(&message.content);
    match &message.content {
        MessageContent::MessagePhoto(_)
        | MessageContent::MessageVideo(_)
        | MessageContent::MessagePaidMedia(_) => {
            let caption = body.formatted().cloned();
            caption.unwrap_or_else(|| body.formatted_summary())
        }
        MessageContent::MessageAnimatedEmoji(single) => custom_emoji::of_single(single).0,
        MessageContent::MessageCall(_) => message_body::plain(message_body::text_of(message)),
        _ => body.formatted_summary(),
    }
}

/// The caption of an album, whichever of its messages has it, or what the album holds.
pub fn album_text(album: &[&Message]) -> FormattedText {
    let has_caption = |message: &&&Message| {
        MessageBody::of(&message.content)
            .caption()
            .is_some_and(|caption| !caption.text.is_empty())
    };
    let Some(first) = album.iter().find(has_caption).or(album.first()) else {
        return FormattedText::default();
    };
    if album.len() == 1 || has_caption(&first) {
        return preview_text(first);
    }
    let count = album.len() as u32;
    let label = match first.content {
        MessageContent::MessagePhoto(_) => ngettext("{count} Photo", "{count} Photos", count),
        MessageContent::MessageVideo(_) => ngettext("{count} Video", "{count} Videos", count),
        _ => return preview_text(first),
    };
    message_body::plain(label.replace("{count}", &count.to_string()))
}

/// A photo, video, animation, video note or sticker as a picture with sides of at most `side`.
/// Only a sticker keeps its shape; what moves stands still.
pub fn list_picture(content: &MessageContent, side: i32) -> Option<ListPicture> {
    let media = media_of(content)
        .or_else(|| paid::media_in(content).into_iter().next())
        .filter(|media| media.kind.is_visual() && !media.is_hidden)?;
    let (file, size) = match content {
        MessageContent::MessagePhoto(m) => {
            let smallest = photo_covering(&m.photo.sizes, side);
            (smallest.map(|size| size.photo.clone()), (side, side))
        }
        MessageContent::MessageSticker(m) => {
            let small = m.sticker.thumbnail.as_ref().map(|it| it.file.clone());
            let size = fit_box(m.sticker.width, m.sticker.height, side);
            (small.or(media.image), size)
        }
        _ => (media.image, (side, side)),
    };
    let has_picture = file.is_some() || media.mini.is_some();
    has_picture.then_some(ListPicture {
        file,
        mini: media.mini,
        size,
        is_round: media.kind == MediaKind::VideoNote,
        is_video: media.kind == MediaKind::Video
            || (media.kind == MediaKind::Locked && media.duration > 0),
    })
}

fn mini(thumbnail: Option<&tdlib_rs::types::Minithumbnail>) -> Option<Vec<u8>> {
    let bytes = glib::base64_decode(&thumbnail?.data);
    (!bytes.is_empty()).then_some(bytes)
}

/// A voice note's waveform: base64 text of 5-bit samples, 0 to 31.
pub fn decode_waveform(encoded: &str) -> Vec<u8> {
    unpack_waveform(&glib::base64_decode(encoded))
}

fn unpack_waveform(bytes: &[u8]) -> Vec<u8> {
    (0..bytes.len() * 8 / 5)
        .map(|index| {
            let bit = index * 5;
            let low = u16::from(bytes[bit / 8]);
            let high = u16::from(bytes.get(bit / 8 + 1).copied().unwrap_or(0));
            (((high << 8 | low) >> (bit % 8)) & 31) as u8
        })
        .collect()
}

/// Packs 5-bit samples (0 to 31) for a sent voice note: the inverse of `unpack_waveform`.
pub fn encode_waveform(samples: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; (samples.len() * 5).div_ceil(8)];
    for (index, sample) in samples.iter().enumerate() {
        let bit = index * 5;
        let shifted = u16::from(sample & 31) << (bit % 8);
        bytes[bit / 8] |= shifted as u8;
        if let Some(high) = bytes.get_mut(bit / 8 + 1) {
            *high |= (shifted >> 8) as u8;
        }
    }
    bytes
}

/// Decoded pictures kept for scrolling back: about 60 pictures of 432 x 432 on a screen with
/// twice the pixels.
const TEXTURE_CACHE_BYTES: usize = 192 * 1024 * 1024;

thread_local! {
    static TEXTURES: TextureCache<TextureKey> = TextureCache::new(TEXTURE_CACHE_BYTES);
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Source {
    File(i32),
    Mini(u64),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct TextureKey {
    source: Source,
    size: (i32, i32),
    /// Pixels per logical pixel, in hundredths.
    ratio: u32,
}

fn file_key(file: &File, size: (i32, i32)) -> TextureKey {
    TextureKey {
        source: Source::File(file.id),
        size,
        ratio: (textures::pixel_ratio() * 100.0) as u32,
    }
}

/// The picture of [`texture`] if it is decoded already.
pub fn ready_texture(file: &File, size: (i32, i32)) -> Option<gdk::Paintable> {
    let texture = TEXTURES.with(|cache| cache.get(&file_key(file, size)))?;
    textures::at_size(&texture, size)
}

/// The picture of a file at exactly `size`, covering it, with the pixels of the sharpest
/// screen. Returns it when it is decoded already; otherwise downloads and decodes it once it
/// is the turn of `widget`, which is going to show it, and calls `on_ready` when the texture
/// is cached.
pub fn texture(
    file: &File,
    size: (i32, i32),
    widget: &impl IsA<gtk::Widget>,
    on_ready: impl FnOnce() + 'static,
) -> Option<gdk::Paintable> {
    let widget = widget.upcast_ref();
    turns::leave(widget, &[Load::Decode, Load::Picture]);
    if let Some(texture) = ready_texture(file, size) {
        return Some(texture);
    }

    let file = latest(file);
    let local_path = file
        .local
        .is_downloading_completed
        .then(|| file.local.path.clone());
    let load = if local_path.is_some() {
        Load::Decode
    } else {
        Load::Picture
    };
    let turn = turns::wait(load, file.id, Some(widget));
    let key = file_key(&file, size);
    let decode = async move {
        let path = match local_path {
            Some(path) => path,
            None => download_now(file.id).await?,
        };
        textures::decode_sharp(path, size, textures::pixel_ratio()).await
    };
    TEXTURES.with(|cache| cache.load(key, Some(turn), decode, on_ready));
    None
}

pub fn mini_texture(
    bytes: &[u8],
    size: (i32, i32),
    on_ready: impl FnOnce() + 'static,
) -> Option<gdk::Paintable> {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let key = TextureKey {
        source: Source::Mini(hash),
        size,
        ratio: 100,
    };
    if let Some(texture) = TEXTURES.with(|cache| cache.get(&key)) {
        return Some(texture.upcast());
    }

    let bytes = bytes.to_vec();
    let at_once = None::<std::future::Ready<_>>;
    let decode = textures::decode_bytes(bytes, size);
    TEXTURES.with(|cache| cache.load(key, at_once, decode, on_ready));
    None
}

/// A picture that fits `max`, decoded for the viewer. Not cached.
pub async fn decode_fit(path: String, max: (i32, i32)) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let (width, height) = Pixbuf::file_info(&path).map(|(_, w, h)| (w, h))?;
        let ratio = (f64::from(max.0) / f64::from(width))
            .min(f64::from(max.1) / f64::from(height))
            .min(1.0);
        let pixbuf = Pixbuf::from_file_at_scale(
            &path,
            ((f64::from(width) * ratio) as i32).max(1),
            ((f64::from(height) * ratio) as i32).max(1),
            false,
        )
        .ok()?;
        Some(textures::texture_from_pixbuf(&pixbuf))
    })
    .await
    .ok()
    .flatten()
}

/// The middle of a picture of `size`, as large as it takes to fill `place`, which is what the
/// paintable reports.
pub fn covering(picture: &gdk::Paintable, size: (i32, i32), place: (i32, i32)) -> gdk::Paintable {
    let (width, height) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let (place_width, place_height) = (f64::from(place.0), f64::from(place.1));
    let scale = (place_width / width).max(place_height / height);
    let (width, height) = (width * scale, height * scale);
    let snapshot = gtk::Snapshot::new();
    snapshot.push_clip(&graphene::Rect::new(
        0.0,
        0.0,
        place.0 as f32,
        place.1 as f32,
    ));
    snapshot.translate(&graphene::Point::new(
        ((place_width - width) / 2.0) as f32,
        ((place_height - height) / 2.0) as f32,
    ));
    picture.snapshot(&snapshot, width, height);
    snapshot.pop();
    let size = graphene::Size::new(place.0 as f32, place.1 as f32);
    snapshot
        .to_paintable(Some(&size))
        .unwrap_or_else(|| placeholder(place))
}

/// An empty paintable that only reports `size`: the picture's natural size before any
/// texture is known.
pub fn placeholder(size: (i32, i32)) -> gdk::Paintable {
    gdk::Paintable::new_empty(size.0, size.1)
}

pub fn clear() {
    downloads::clear();
    song_cover::clear();
    TEXTURES.with(TextureCache::clear);
}
