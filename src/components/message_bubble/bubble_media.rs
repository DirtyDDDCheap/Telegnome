use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Deref;
use std::rc::{Rc, Weak};

use gettextrs::gettext;
use relm4::gtk::{gdk, prelude::*};
use relm4::{adw, gtk};
use tdlib_rs::types::File;

use super::MessageRow;
use super::picking;
use super::stats::{Meta, Stamp};
use crate::components::classes::Classes;
use crate::components::cover::Cover;
use crate::components::media_drag;
use crate::components::name_tag;
use crate::components::new_row::part;
use crate::components::picture_frame::Frame;
use crate::components::spoiler::{self, Hidden};
use crate::features::media;
use crate::features::media::animation::{self, Playback};
use crate::features::media::downloads::{self, Watch};
use crate::features::media::{Media, MediaKind, MediaState, automatic, viewer};
use crate::features::player::{self, screen};
use crate::features::transcript::Transcript;
use crate::libs::format;
use crate::libs::turns::{self, Load};
use crate::modules::power::Motion;

/// Opens one of several pictures in one message: its id and which one.
pub const OPEN_PART: &str = "msg.open-part";

type Uncover = Box<dyn FnOnce()>;

/// The widgets of a message's media: a picture with overlays, or a card. Each is made for the
/// first message that needs it: most rows show a text and nothing else.
#[derive(Clone)]
pub struct MediaContent(Rc<Parts>);

pub struct Parts {
    pub picture_box: gtk::Overlay,
    pub card: gtk::Box,
    pictured: OnceCell<PictureParts>,
    carded: OnceCell<CardParts>,
    has_caption: Cell<bool>,
    /// Shows the picture; only there while it is covered.
    uncover: RefCell<Option<Uncover>>,
    waveform_data: Rc<RefCell<Vec<u8>>>,
    /// The message the recycled widgets show now; late results for other rows are dropped.
    pub message_id: Rc<Cell<i64>>,
    /// Which one this is of several in one message.
    pub part: Cell<Option<i32>>,
    /// The row's interest in its media file; dropped when the row is unbound.
    watch: RefCell<Vec<Watch>>,
    playback: RefCell<Option<Playback>>,
    /// What a drag takes along.
    media: Rc<RefCell<Option<Media>>>,
}

struct PictureParts {
    /// Makes the place smaller with its shape kept in a narrow chat.
    frame: Frame,
    picture: gtk::Picture,
    /// Fills the sides of a narrow picture that has a text.
    backdrop: gtk::Picture,
    /// Over a picture that is hidden until a click.
    cover: gtk::DrawingArea,
    button: gtk::Image,
    chip: gtk::Label,
    /// Around a round video message that plays.
    ring: gtk::DrawingArea,
    /// The time over a picture without a text.
    stamp: Meta,
    progress: gtk::ProgressBar,
}

struct CardParts {
    button: gtk::Button,
    /// The button's icon, over the album cover of a song.
    cover: Cover,
    title: gtk::Label,
    detail: gtk::Label,
    waveform: gtk::DrawingArea,
    /// Shows a voice message as text.
    transcribe: gtk::Button,
}

impl Deref for MediaContent {
    type Target = Parts;

    fn deref(&self) -> &Parts {
        &self.0
    }
}

impl PictureParts {
    fn new(root: &gtk::Overlay) -> Self {
        let stamp = Meta::new(&["osd", "media-chip", "numeric"]);
        stamp.root.set_can_target(false);
        let backdrop = gtk::Picture::builder()
            .css_classes(["media-backdrop"])
            .can_shrink(true)
            .content_fit(gtk::ContentFit::Cover)
            .can_target(false)
            .visible(false)
            .build();
        let picture = gtk::Picture::builder()
            .can_shrink(true)
            .content_fit(gtk::ContentFit::Cover)
            .build();
        let cover = spoiler::picture_cover();
        let button = gtk::Image::builder()
            .css_classes(["osd", "media-button"])
            .pixel_size(24)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .can_target(false)
            .build();
        let chip = gtk::Label::builder()
            .css_classes(["osd", "media-chip"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .can_target(false)
            .build();
        let ring = screen::ring();
        let progress = gtk::ProgressBar::builder()
            .css_classes(["osd"])
            .valign(gtk::Align::End)
            .visible(false)
            .can_target(false)
            .build();
        let frame = Frame::new(&backdrop, (1, 1));
        root.set_child(Some(&frame));
        root.add_overlay(&picture);
        root.add_overlay(&cover);
        root.add_overlay(&button);
        root.add_overlay(&chip);
        root.add_overlay(&stamp.root);
        root.add_overlay(&ring);
        root.add_overlay(&progress);
        Self {
            frame,
            picture,
            backdrop,
            cover,
            button,
            chip,
            ring,
            stamp,
            progress,
        }
    }
}

impl CardParts {
    fn new(root: &gtk::Box) -> Self {
        let cover = Cover::new(CARD_BUTTON);
        let button = gtk::Button::builder()
            .css_classes(["circular", "suggested-action", "card-button"])
            .valign(gtk::Align::Center)
            .child(&cover.root)
            .build();
        let title = gtk::Label::builder()
            .css_classes(["heading"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .max_width_chars(28)
            .build();
        let waveform = gtk::DrawingArea::builder()
            .css_classes(["waveform"])
            .content_width(WAVEFORM_WIDTH)
            .content_height(WAVEFORM_HEIGHT)
            .halign(gtk::Align::Start)
            .visible(false)
            .build();
        let detail = gtk::Label::builder()
            .css_classes(["caption", "card-detail", "dim-label"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let texts = part()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .build();
        texts.append(&title);
        texts.append(&waveform);
        texts.append(&detail);
        let transcribe = gtk::Button::builder()
            .css_classes(["transcribe"])
            .valign(gtk::Align::Center)
            .margin_start(4)
            .visible(false)
            .build();
        root.append(&button);
        root.append(&texts);
        root.append(&transcribe);
        Self {
            button,
            cover,
            title,
            detail,
            waveform,
            transcribe,
        }
    }
}

impl MediaContent {
    pub fn new() -> Self {
        let picture_box = gtk::Overlay::builder()
            .css_classes(["media"])
            .visible(false)
            // Rounds the corners: GTK clips to the border radius.
            .overflow(gtk::Overflow::Hidden)
            .build();
        let card = part().spacing(8).visible(false).build();
        Self(Rc::new(Parts {
            picture_box,
            card,
            pictured: OnceCell::new(),
            carded: OnceCell::new(),
            has_caption: Cell::default(),
            uncover: RefCell::default(),
            waveform_data: Rc::default(),
            message_id: Rc::default(),
            part: Cell::default(),
            watch: RefCell::default(),
            playback: RefCell::default(),
            media: Rc::default(),
        }))
    }

    fn pictured(&self) -> &PictureParts {
        self.pictured.get_or_init(|| {
            connect_picture(self);
            PictureParts::new(&self.picture_box)
        })
    }

    fn carded(&self) -> &CardParts {
        self.carded.get_or_init(|| {
            let parts = CardParts::new(&self.card);
            connect_card(self, &parts);
            parts
        })
    }

    /// Goes over the picture's own parts.
    pub fn add_over_picture(&self, widget: &impl IsA<gtk::Widget>) {
        self.pictured();
        self.picture_box.add_overlay(widget);
    }

    /// Goes after `bind`, which makes the place for it.
    pub fn set_views(&self, count: i32) {
        if let Some(parts) = self.pictured.get() {
            parts.stamp.set_views(count);
        }
    }

    /// For what the widgets themselves hold: a strong one would keep them alive for good.
    fn downgrade(&self) -> Weak<Parts> {
        Rc::downgrade(&self.0)
    }

    pub fn unbind(&self) {
        self.message_id.set(0);
        self.watch.borrow_mut().clear();
        turns::leave(self.card.upcast_ref(), &[Load::File]);
        if let Some(parts) = self.pictured.get() {
            turns::leave(parts.picture.upcast_ref(), &Load::ALL);
        }
        self.playback.take();
        self.leave_screen();
        self.media.take();
        self.uncover.take();
    }

    fn leave_screen(&self) {
        if let Some(parts) = self.pictured.get() {
            screen::leave(&parts.picture);
        }
    }

    /// Before `bind`: a picture's place is wide enough for a text under it then.
    pub fn set_captioned(&self, has_caption: bool) {
        self.has_caption.set(has_caption);
    }

    /// Shows the message's media, or hides the media widgets. Returns whether the time is on
    /// a chip over the picture instead of in the text row.
    pub fn bind(
        &self,
        message_id: i64,
        media: Option<&Media>,
        can_stamp: bool,
        date: &Stamp,
    ) -> bool {
        self.message_id.set(message_id);
        self.watch.borrow_mut().clear();
        self.playback.take();
        self.leave_screen();
        self.picture_box.set_visible(false);
        self.card.set_visible(false);
        self.media.replace(media.cloned());
        let Some(media) = media else {
            return false;
        };

        let is_covered = media.is_hidden && !spoiler::is_uncovered(Hidden::Picture, message_id);
        let (view, shown) = (self.downgrade(), media.clone());
        self.uncover.replace(is_covered.then(|| {
            let uncover = move || {
                if let Some(view) = view.upgrade() {
                    MediaContent(view).show_covered(message_id, &shown);
                }
            };
            Box::new(uncover) as Uncover
        }));

        let is_circle = media.kind == MediaKind::VideoNote;
        // A circle has no corners for them.
        let has_stamp = media.kind.is_visual() && can_stamp && !is_circle;
        if media.kind.is_visual() {
            let parts = self.pictured();
            parts.ring.set_visible(false);
            parts.cover.set_visible(is_covered);
            parts.cover.set_opacity(1.0);
            let (across, down) = if is_circle {
                (gtk::Align::Center, gtk::Align::End)
            } else {
                (gtk::Align::Start, gtk::Align::Start)
            };
            parts.chip.set_halign(across);
            parts.chip.set_valign(down);
            self.bind_picture(message_id, media);
            parts.stamp.set_date(date);
            // A click on its effect plays it.
            parts.stamp.root.set_can_target(date.effect_id != 0);
            parts.stamp.root.set_visible(has_stamp);
        } else {
            let parts = self.carded();
            self.card.set_visible(true);
            self.bind_cover(media);
            parts.title.set_label(&media.title);
            let is_voice = media.kind == MediaKind::VoiceNote;
            parts.title.set_visible(!is_voice);
            parts.waveform.set_visible(is_voice);
            self.waveform_data.replace(media.waveform.clone());
            parts.waveform.queue_draw();
        }

        refresh_media(self, media, &downloads::latest(&media.file));
        let (view, shown) = (self.downgrade(), media.clone());
        let watch = downloads::watch(&media.file, move |file| {
            if let Some(view) = view.upgrade() {
                let content = MediaContent(view);
                refresh_media(&content, &shown, file);
                // Once a song is there, a cover inside it can be found.
                let is_bare_song = shown.kind == MediaKind::Audio && shown.image.is_none();
                if is_bare_song && file.local.is_downloading_completed {
                    content.show_cover(&shown);
                }
            }
        });
        self.watch.borrow_mut().push(watch);

        let file = downloads::latest(&media.file);
        if automatic::downloads(media) && media::media_state(&file) == MediaState::Download {
            let place: &gtk::Widget = if media.kind.is_visual() {
                self.pictured().picture.upcast_ref()
            } else {
                self.card.upcast_ref()
            };
            downloads::prefetch(&media.file, place);
        }
        has_stamp
    }

    /// `label` names the button, which is only there for a voice message.
    pub fn offer_transcript(&self, label: Option<String>, row: &MessageRow) {
        let is_voice = row
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::VoiceNote);
        let Some(label) = label.filter(|_| is_voice) else {
            if let Some(parts) = self.carded.get() {
                parts.transcribe.set_visible(false);
            }
            return;
        };
        let button = &self.carded().transcribe;
        button.set_visible(true);
        button.set_tooltip_text(Some(&label));
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        let is_pending =
            row.is_transcript_open && matches!(row.transcript, None | Some(Transcript::Pending(_)));
        if is_pending {
            button.set_child(Some(&adw::Spinner::new()));
        } else if row.is_transcript_open {
            button.set_icon_name("ggram-up-symbolic");
        } else {
            button.set_icon_name("insert-text-symbolic");
        }
    }

    fn bind_cover(&self, media: &Media) {
        self.show_cover(media);
        if let Some(image) = &media.image {
            // A row scrolled past cancels its pending download.
            let watch = downloads::watch(image, |_| {});
            self.watch.borrow_mut().push(watch);
        }
    }

    fn show_cover(&self, media: &Media) {
        let parts = self.carded();
        let button = parts.button.clone();
        // Else the accent colour shines through at the round edge.
        let on_found = move || button.remove_css_class("suggested-action");
        let image = media.image.as_ref();
        let song = (media.kind == MediaKind::Audio).then_some(&media.file);
        if parts.cover.show_song(image, song, on_found) {
            parts.button.remove_css_class("suggested-action");
        } else {
            parts.button.add_css_class("suggested-action");
        }
    }

    /// A round video message loops without its sound until it is clicked: then the player's
    /// pictures show instead.
    fn show_circle(&self, media: &Media, file: &File) {
        let is_open = player::is_open(file);
        let parts = self.pictured();
        parts.ring.set_visible(is_open);
        if is_open == screen::is_on(&parts.picture) {
            return;
        }
        if is_open {
            self.playback.take();
            screen::show_on(file, &parts.picture, &parts.ring);
        } else {
            screen::leave(&parts.picture);
            let motion = media.motion.filter(|_| self.playback.borrow().is_none());
            if let Some(motion) = motion {
                let playback = animation::play(
                    &parts.picture,
                    &media.file,
                    motion,
                    media.size,
                    Motion::Videos,
                );
                self.playback.replace(Some(playback));
            }
        }
    }

    fn autoplay(&self, media: &Media, file: &File) {
        let is_new = !self.is_covered() && self.playback.borrow().is_none();
        if let Some(motion) = automatic::plays(media, file).filter(|_| is_new) {
            let kind = match media.kind {
                MediaKind::Animation => Motion::Gifs,
                MediaKind::Sticker => Motion::Stickers,
                _ => Motion::Videos,
            };
            let picture = &self.pictured().picture;
            let playback = animation::play(picture, &media.file, motion, media.size, kind);
            self.playback.replace(Some(playback));
        }
    }

    /// Downloads a photo that waited for a click. `false` when there is none.
    fn fetch_photo(&self) -> bool {
        let media = self.media.borrow().clone();
        let Some(media) = media.filter(|media| !self.is_covered() && automatic::waits(media))
        else {
            return false;
        };
        if let Some(image) = &media.image {
            downloads::download(image);
        }
        self.bind_picture(self.message_id.get(), &media);
        refresh_media(self, &media, &downloads::latest(&media.file));
        true
    }

    fn widen(&self, media: &Media) {
        let (width, height) = media.size;
        let parts = self.pictured();
        let place = media::captioned_width(width);
        let is_framed = matches!(
            media.kind,
            MediaKind::Photo | MediaKind::Video | MediaKind::Animation | MediaKind::Locked
        );
        let is_wider = self.has_caption.get() && is_framed && place > width;
        parts.backdrop.set_visible(is_wider);
        parts
            .frame
            .set_size((if is_wider { place } else { width }, height));
        if !is_wider {
            parts.backdrop.set_paintable(None::<&gdk::Paintable>);
            parts.picture.set_halign(gtk::Align::Fill);
            return;
        }
        parts.picture.set_halign(gtk::Align::Center);
        let place = (place, height);
        parts
            .backdrop
            .set_paintable(Some(&media::placeholder(place)));
        let Some(bytes) = media.mini.clone() else {
            return;
        };
        let (backdrop, current, id) = (
            parts.backdrop.clone(),
            self.message_id.clone(),
            self.message_id.get(),
        );
        let size = media.size;
        let ready = media::mini_texture(&bytes.clone(), size, move || {
            if current.get() == id {
                let mini = media::mini_texture(&bytes, size, || {});
                backdrop.set_paintable(mini.map(|it| media::covering(&it, size, place)).as_ref());
            }
        });
        if let Some(mini) = ready {
            let backdrop = media::covering(&mini, size, place);
            parts.backdrop.set_paintable(Some(&backdrop));
        }
    }

    fn is_covered(&self) -> bool {
        self.uncover.borrow().is_some()
    }

    fn show_covered(&self, message_id: i64, media: &Media) {
        spoiler::uncover(Hidden::Picture, message_id);
        self.bind_picture(message_id, media);
        refresh_media(self, media, &downloads::latest(&media.file));
        let cover = &self.pictured().cover;
        let view = self.downgrade();
        spoiler::fade_out(cover, move || {
            // The row may show another covered picture by then.
            if let Some(view) = view.upgrade().map(MediaContent) {
                view.pictured().cover.set_visible(view.is_covered());
            }
        });
    }

    /// The picture's size is final here, before any download: the placeholder paintable
    /// reports it, and textures are decoded to exactly it.
    fn bind_picture(&self, message_id: i64, media: &Media) {
        let size = media.size;
        let parts = self.pictured();
        // The shown picture is another file than the one the viewer opens: interest in it
        // too, so a row scrolled past cancels its pending download.
        let is_unseen = self.is_covered() || automatic::waits(media);
        let image = media.image.clone().filter(|_| !is_unseen);
        if let Some(image) = &image {
            let watch = downloads::watch(image, |_| {});
            self.watch.borrow_mut().push(watch);
        }
        name_tag::set(&parts.picture, viewer::picture_name(message_id));
        self.picture_box.set_visible(true);
        self.widen(media);
        self.picture_box.put_css_classes(match media.kind {
            MediaKind::VideoNote => &["media", "circle"],
            MediaKind::Sticker => &["media", "sticker"],
            _ => &["media"],
        });
        parts.picture.set_paintable(Some(&media::placeholder(size)));
        self.autoplay(media, &downloads::latest(&media.file));

        let has_full = Rc::new(Cell::new(false));
        let show = {
            let (picture, current, has_full) = (
                parts.picture.clone(),
                self.message_id.clone(),
                has_full.clone(),
            );
            let id = message_id;
            move |texture: &gdk::Paintable, is_full: bool| {
                let is_late = (has_full.get() && !is_full) || animation::is_playing(&picture);
                if current.get() != id || is_late {
                    return;
                }
                has_full.set(has_full.get() || is_full);
                picture.set_paintable(Some(texture));
            }
        };

        if let Some(image) = image {
            let on_full = show.clone();
            let cached = media::texture(&image, size, &parts.picture, {
                let image = image.clone();
                move || {
                    if let Some(texture) = media::ready_texture(&image, size) {
                        on_full(&texture, true);
                    }
                }
            });
            if let Some(texture) = cached {
                show(&texture, true);
                return;
            }
        }
        if let Some(bytes) = &media.mini {
            let on_mini = show.clone();
            let cached = media::mini_texture(bytes, size, {
                let bytes = bytes.clone();
                move || {
                    if let Some(texture) = media::mini_texture(&bytes, size, || {}) {
                        on_mini(&texture, false);
                    }
                }
            });
            if let Some(texture) = cached {
                show(&texture, false);
            }
        }
    }
}

/// Narrow enough for a voice card to fit the chat pane at its smallest width.
const WAVEFORM_WIDTH: i32 = 96;
const WAVEFORM_HEIGHT: i32 = 24;
const CARD_BUTTON: i32 = 48;
const BAR_WIDTH: f64 = 3.0;
pub(crate) const BAR_STEP: i32 = 5;
const MIN_BAR_HEIGHT: f64 = 4.0;

/// The button, chip, progress bar and card text for the file's state.
fn refresh_media(widgets: &MediaContent, media: &Media, file: &File) {
    let state = media::media_state(file);
    let is_active = state == MediaState::Active;
    let is_playing = player::is_playing(file);
    let total = format::format_file_size(file.size.max(file.expected_size));
    let done = format::format_file_size(if file.remote.is_uploading_active {
        file.remote.uploaded_size
    } else {
        file.local.downloaded_size
    });
    let transfer = format!("{done} / {total}");

    if widgets.is_covered() {
        let parts = widgets.pictured();
        parts.button.set_visible(false);
        parts.chip.set_visible(false);
        parts.progress.set_visible(false);
        return;
    }
    if media.kind == MediaKind::VideoNote {
        widgets.show_circle(media, file);
    }
    if matches!(media.kind, MediaKind::Animation | MediaKind::Video) {
        widgets.autoplay(media, file);
    }
    if media.kind.is_visual() {
        let parts = widgets.pictured();
        let plays = widgets.playback.borrow().is_some();
        let icon = match (media.kind, state) {
            (MediaKind::Animation | MediaKind::Video, MediaState::Open) if plays => None,
            (MediaKind::VideoNote, MediaState::Open) => {
                (player::is_open(file) && !is_playing).then_some("ggram-play-symbolic")
            }
            (MediaKind::Photo, _) if automatic::waits(media) => Some("ggram-download-symbolic"),
            (MediaKind::Photo | MediaKind::Sticker, _) => None,
            (MediaKind::Embed, _) => Some("ggram-play-symbolic"),
            (MediaKind::Locked, _) => Some("ggram-lock-symbolic"),
            (_, MediaState::Active) => Some("ggram-stop-symbolic"),
            (_, MediaState::Download) => Some("ggram-download-symbolic"),
            (_, MediaState::Open) => Some("ggram-play-symbolic"),
        };
        parts.button.set_visible(icon.is_some());
        parts.button.set_icon_name(icon);

        let chip = match media.kind {
            _ if is_active => transfer,
            MediaKind::Photo | MediaKind::Sticker => String::new(),
            MediaKind::Embed | MediaKind::Locked if media.duration == 0 => String::new(),
            MediaKind::Animation => gettext("GIF"),
            _ => format::format_duration(media.duration),
        };
        let chip = match (chip.is_empty(), media.badge.is_empty()) {
            (_, true) => chip,
            (true, false) => media.badge.clone(),
            (false, false) => format!("{chip} · {}", media.badge),
        };
        let is_gif_on = media.kind == MediaKind::Animation && plays && !is_active;
        parts.chip.set_visible(!chip.is_empty() && !is_gif_on);
        parts.chip.set_label(&chip);
        parts.progress.set_visible(is_active);
        parts.progress.set_fraction(media::progress(file));
        return;
    }

    let icon = match (media.kind, state) {
        (_, MediaState::Active) => "ggram-stop-symbolic",
        (MediaKind::Document, MediaState::Download) => "ggram-download-symbolic",
        (MediaKind::Document, MediaState::Open) => "document-open-symbolic",
        (_, MediaState::Open) if is_playing => "ggram-pause-symbolic",
        _ => "ggram-play-symbolic",
    };
    let parts = widgets.carded();
    parts.cover.set_icon(Some(icon));
    parts
        .detail
        .set_label(if is_active { &transfer } else { &media.detail });
}

/// A click on the picture opens the viewer.
fn connect_picture(content: &MediaContent) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let view = content.downgrade();
    click.connect_released(move |gesture, _, _, _| {
        let (Some(widget), Some(view)) = (gesture.widget(), view.upgrade().map(MediaContent))
        else {
            return;
        };
        let is_picking = picking::is_on();
        if !is_picking && view.fetch_photo() {
            return;
        }
        let covered = view.uncover.borrow_mut().take_if(|_| !is_picking);
        let action = if covered.is_some() {
            "msg.media-uncovered"
        } else {
            "msg.open-media"
        };
        covered.into_iter().for_each(|uncover| uncover());
        let id = view.message_id.get();
        let _ = match view.part.get().filter(|_| !is_picking) {
            Some(part) => widget.activate_action(OPEN_PART, Some(&(id, part).to_variant())),
            None => widget.activate_action(action, Some(&id.to_variant())),
        };
    });
    content.picture_box.add_controller(click);
    media_drag::add_source(&content.picture_box, &content.media);
}

/// The button downloads, plays or opens.
fn connect_card(content: &MediaContent, parts: &CardParts) {
    let data = content.waveform_data.clone();
    parts
        .waveform
        .set_draw_func(move |area, cr, width, height| {
            draw_waveform(area, cr, width, height, &data.borrow());
        });
    media_drag::add_source(&content.card, &content.media);

    for (button, action) in [
        (&parts.button, "msg.media-action"),
        (&parts.transcribe, "msg.transcribe"),
    ] {
        let id = content.message_id.clone();
        button.connect_clicked(move |button| {
            let _ = button.activate_action(action, Some(&id.get().to_variant()));
        });
    }
}

/// One round-capped bar per sample, 3 px wide with 2 px gaps, in the label's colour.
pub(crate) fn draw_waveform(
    area: &gtk::DrawingArea,
    cr: &relm4::gtk::cairo::Context,
    width: i32,
    height: i32,
    samples: &[u8],
) {
    if samples.is_empty() {
        return;
    }

    let color = area.color();
    cr.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        f64::from(color.alpha()),
    );
    cr.set_line_width(BAR_WIDTH);
    cr.set_line_cap(relm4::gtk::cairo::LineCap::Round);
    let bars = usize::try_from(width / BAR_STEP).unwrap_or_default().max(1);
    for bar in 0..bars {
        let sample = samples[bar * samples.len() / bars];
        let bar_height = (f64::from(sample) / 31.0 * f64::from(height)).max(MIN_BAR_HEIGHT);
        let x = bar as f64 * f64::from(BAR_STEP) + BAR_WIDTH / 2.0;
        let top = (f64::from(height) - bar_height) / 2.0 + BAR_WIDTH / 2.0;
        cr.move_to(x, top);
        cr.line_to(x, top + bar_height - BAR_WIDTH);
    }
    let _ = cr.stroke();
}
