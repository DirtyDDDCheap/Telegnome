use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk::{gdk, prelude::*};
use relm4::{adw, gtk};
use tdlib_rs::types::File;

use super::MessageRow;
use super::picking;
use super::stats::{Meta, Stamp};
use crate::components::cover::Cover;
use crate::components::media_drag;
use crate::components::spoiler::{self, Hidden};
use crate::features::media;
use crate::features::media::animation::{self, Playback};
use crate::features::media::downloads::{self, Watch};
use crate::features::media::{Media, MediaKind, MediaState, automatic, viewer};
use crate::features::player::{self, screen};
use crate::features::transcript::Transcript;
use crate::libs::format;
use crate::modules::power::Motion;

type Uncover = Box<dyn FnOnce()>;

/// The widgets of a message's media: a picture with overlays, or a card. Both are built
/// once in `setup` and only shown or hidden in `bind`.
#[derive(Clone)]
pub struct MediaContent {
    pub picture_box: gtk::Overlay,
    picture: gtk::Picture,
    /// Fills the sides of a narrow picture that has a text.
    backdrop: gtk::Picture,
    has_caption: Rc<Cell<bool>>,
    /// Over a picture that is hidden until a click.
    cover: gtk::DrawingArea,
    /// Shows the picture; only there while it is covered.
    uncover: Rc<RefCell<Option<Uncover>>>,
    button: gtk::Image,
    chip: gtk::Label,
    /// Around a round video message that plays.
    ring: gtk::DrawingArea,
    /// The time over a picture without a text.
    pub stamp: Meta,
    progress: gtk::ProgressBar,
    pub card: gtk::Box,
    card_button: gtk::Button,
    /// The button's icon, over the album cover of a song.
    song_cover: Cover,
    card_title: gtk::Label,
    card_detail: gtk::Label,
    waveform: gtk::DrawingArea,
    /// Shows a voice message as text.
    transcribe: gtk::Button,
    waveform_data: Rc<RefCell<Vec<u8>>>,
    /// The message the recycled widgets show now; late results for other rows are dropped.
    pub message_id: Rc<Cell<i64>>,
    /// The row's interest in its media file; dropped when the row is unbound.
    watch: Rc<RefCell<Vec<Watch>>>,
    playback: Rc<RefCell<Option<Playback>>>,
    /// What a drag takes along.
    media: Rc<RefCell<Option<Media>>>,
}

impl MediaContent {
    pub fn new() -> Self {
        let stamp = Meta::new(&["osd", "media-chip", "numeric"]);
        stamp.root.set_can_target(false);
        let stamp_root = &stamp.root;
        let song_cover = Cover::new(CARD_BUTTON);
        let cover = spoiler::picture_cover();
        let grain = &cover;
        let ring = screen::ring();
        let ring_area = &ring;
        relm4::view! {
            #[name = "picture_box"]
            gtk::Overlay {
                add_css_class: "media",
                set_visible: false,
                // Rounds the corners: GTK clips to the border radius.
                set_overflow: gtk::Overflow::Hidden,

                #[name = "backdrop"]
                gtk::Picture {
                    add_css_class: "media-backdrop",
                    set_can_shrink: true,
                    set_content_fit: gtk::ContentFit::Cover,
                    set_can_target: false,
                    set_visible: false,
                },

                add_overlay: picture = &gtk::Picture {
                    set_can_shrink: true,
                    set_content_fit: gtk::ContentFit::Cover,
                },
                set_measure_overlay: (&picture, true),

                add_overlay: grain,

                add_overlay: button = &gtk::Image {
                    add_css_class: "osd",
                    add_css_class: "media-button",
                    set_pixel_size: 24,
                    set_halign: gtk::Align::Center,
                    set_valign: gtk::Align::Center,
                    set_can_target: false,
                },

                add_overlay: chip = &gtk::Label {
                    add_css_class: "osd",
                    add_css_class: "media-chip",
                    set_halign: gtk::Align::Start,
                    set_valign: gtk::Align::Start,
                    set_can_target: false,
                },

                add_overlay: stamp_root,

                add_overlay: ring_area,

                add_overlay: progress = &gtk::ProgressBar {
                    add_css_class: "osd",
                    set_valign: gtk::Align::End,
                    set_visible: false,
                    set_can_target: false,
                },
            },

            #[name = "card"]
            gtk::Box {
                set_spacing: 8,
                set_visible: false,

                #[name = "card_button"]
                gtk::Button {
                    add_css_class: "circular",
                    add_css_class: "suggested-action",
                    add_css_class: "card-button",
                    set_valign: gtk::Align::Center,
                    set_child: Some(&song_cover.root),
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_valign: gtk::Align::Center,

                    #[name = "card_title"]
                    gtk::Label {
                        add_css_class: "heading",
                        set_xalign: 0.0,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_single_line_mode: true,
                        set_max_width_chars: 28,
                    },

                    #[name = "waveform"]
                    gtk::DrawingArea {
                        add_css_class: "waveform",
                        set_content_width: WAVEFORM_WIDTH,
                        set_content_height: WAVEFORM_HEIGHT,
                        set_halign: gtk::Align::Start,
                        set_visible: false,
                    },

                    #[name = "card_detail"]
                    gtk::Label {
                        add_css_class: "caption",
                        add_css_class: "card-detail",
                        add_css_class: "dim-label",
                        set_xalign: 0.0,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                        set_single_line_mode: true,
                    },
                },

                #[name = "transcribe"]
                gtk::Button {
                    add_css_class: "transcribe",
                    set_valign: gtk::Align::Center,
                    set_margin_start: 4,
                    set_visible: false,
                },
            },
        }

        let content = MediaContent {
            picture_box,
            picture,
            backdrop,
            has_caption: Rc::default(),
            cover,
            uncover: Rc::default(),
            button,
            chip,
            ring,
            stamp,
            progress,
            card,
            card_button,
            song_cover,
            card_title,
            card_detail,
            waveform,
            transcribe,
            waveform_data: Rc::default(),
            message_id: Rc::default(),
            watch: Rc::default(),
            playback: Rc::default(),
            media: Rc::default(),
        };
        connect_media(&content);
        content
    }

    pub fn unbind(&self) {
        self.message_id.set(0);
        self.watch.borrow_mut().clear();
        self.playback.take();
        screen::leave(&self.picture);
        self.media.take();
        self.uncover.take();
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
        screen::leave(&self.picture);
        self.ring.set_visible(false);
        self.picture_box.set_visible(false);
        self.card.set_visible(false);
        self.media.replace(media.cloned());
        let Some(media) = media else {
            return false;
        };

        let is_covered = media.is_hidden && !spoiler::is_uncovered(Hidden::Picture, message_id);
        self.cover.set_visible(is_covered);
        self.cover.set_opacity(1.0);
        let (view, shown) = (self.clone(), media.clone());
        self.uncover.replace(is_covered.then(|| {
            let uncover = move || view.show_covered(message_id, &shown);
            Box::new(uncover) as Uncover
        }));

        let is_circle = media.kind == MediaKind::VideoNote;
        // A circle has no corners for them.
        let has_stamp = media.kind.is_visual() && can_stamp && !is_circle;
        self.chip.set_halign(if is_circle {
            gtk::Align::Center
        } else {
            gtk::Align::Start
        });
        self.chip.set_valign(if is_circle {
            gtk::Align::End
        } else {
            gtk::Align::Start
        });
        if media.kind.is_visual() {
            self.bind_picture(message_id, media);
            self.stamp.set_date(date);
        } else {
            self.card.set_visible(true);
            self.bind_cover(media.image.as_ref());
            self.card_title.set_label(&media.title);
            let is_voice = media.kind == MediaKind::VoiceNote;
            self.card_title.set_visible(!is_voice);
            self.waveform.set_visible(is_voice);
            self.waveform_data.replace(media.waveform.clone());
            self.waveform.queue_draw();
        }
        self.stamp.root.set_visible(has_stamp);

        refresh_media(self, media, &downloads::latest(&media.file));
        let (view, shown) = (self.clone(), media.clone());
        let watch = downloads::watch(&media.file, move |file| {
            refresh_media(&view, &shown, file);
        });
        self.watch.borrow_mut().push(watch);

        let file = downloads::latest(&media.file);
        if automatic::downloads(media) && media::media_state(&file) == MediaState::Download {
            downloads::prefetch(&media.file);
        }
        has_stamp
    }

    /// `label` names the button, which is only there for a voice message.
    pub fn offer_transcript(&self, label: Option<String>, row: &MessageRow) {
        let is_voice = row
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::VoiceNote);
        let label = label.filter(|_| is_voice);
        self.transcribe.set_visible(label.is_some());
        let Some(label) = label else {
            return;
        };
        self.transcribe.set_tooltip_text(Some(&label));
        self.transcribe
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        let is_pending =
            row.is_transcript_open && matches!(row.transcript, None | Some(Transcript::Pending(_)));
        if is_pending {
            self.transcribe.set_child(Some(&adw::Spinner::new()));
        } else if row.is_transcript_open {
            self.transcribe.set_icon_name("ggram-up-symbolic");
        } else {
            self.transcribe.set_icon_name("insert-text-symbolic");
        }
    }

    fn bind_cover(&self, image: Option<&File>) {
        self.song_cover.show(image);
        // Else the accent colour shines through at the round edge.
        if let Some(image) = image {
            self.card_button.remove_css_class("suggested-action");
            // A row scrolled past cancels its pending download.
            let watch = downloads::watch(image, |_| {});
            self.watch.borrow_mut().push(watch);
        } else {
            self.card_button.add_css_class("suggested-action");
        }
    }

    /// A round video message loops without its sound until it is clicked: then the player's
    /// pictures show instead.
    fn show_circle(&self, media: &Media, file: &File) {
        let is_open = player::is_open(file);
        self.ring.set_visible(is_open);
        if is_open == screen::is_on(&self.picture) {
            return;
        }
        if is_open {
            self.playback.take();
            screen::show_on(file, &self.picture, &self.ring);
        } else {
            screen::leave(&self.picture);
            let motion = media.motion.filter(|_| self.playback.borrow().is_none());
            if let Some(motion) = motion {
                let playback = animation::play(
                    &self.picture,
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
            let playback = animation::play(&self.picture, &media.file, motion, media.size, kind);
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
        let place = media::captioned_width(width);
        let is_framed = matches!(
            media.kind,
            MediaKind::Photo | MediaKind::Video | MediaKind::Animation
        );
        let is_wider = self.has_caption.get() && is_framed && place > width;
        self.backdrop.set_visible(is_wider);
        self.backdrop.set_paintable(None::<&gdk::Paintable>);
        if !is_wider {
            self.picture.set_halign(gtk::Align::Fill);
            self.picture.set_size_request(-1, -1);
            return;
        }
        self.picture.set_halign(gtk::Align::Center);
        self.picture.set_size_request(width, height);
        self.backdrop.set_size_request(place, height);
        let Some(bytes) = media.mini.clone() else {
            return;
        };
        let (backdrop, current, id) = (
            self.backdrop.clone(),
            self.message_id.clone(),
            self.message_id.get(),
        );
        let size = media.size;
        let ready = media::mini_texture(&bytes.clone(), size, move || {
            if current.get() == id {
                backdrop.set_paintable(media::mini_texture(&bytes, size, || {}).as_ref());
            }
        });
        if ready.is_some() {
            self.backdrop.set_paintable(ready.as_ref());
        }
    }

    fn is_covered(&self) -> bool {
        self.uncover.borrow().is_some()
    }

    fn show_covered(&self, message_id: i64, media: &Media) {
        spoiler::uncover(Hidden::Picture, message_id);
        self.bind_picture(message_id, media);
        refresh_media(self, media, &downloads::latest(&media.file));
        let (cover, uncover) = (self.cover.clone(), self.uncover.clone());
        // The row may show another covered picture by then.
        spoiler::fade_out(&self.cover, move || {
            cover.set_visible(uncover.borrow().is_some());
        });
    }

    /// The picture's size is final here, before any download: the placeholder paintable
    /// reports it, and textures are decoded to exactly it.
    fn bind_picture(&self, message_id: i64, media: &Media) {
        let size = media.size;
        // The shown picture is another file than the one the viewer opens: interest in it
        // too, so a row scrolled past cancels its pending download.
        let is_unseen = self.is_covered() || automatic::waits(media);
        let image = media.image.clone().filter(|_| !is_unseen);
        if let Some(image) = &image {
            let watch = downloads::watch(image, |_| {});
            self.watch.borrow_mut().push(watch);
        }
        self.picture
            .set_widget_name(&viewer::picture_name(message_id));
        self.picture_box.set_visible(true);
        self.picture_box.set_size_request(-1, size.1);
        self.widen(media);
        self.picture_box.set_css_classes(match media.kind {
            MediaKind::VideoNote => &["media", "circle"],
            MediaKind::Sticker => &["media", "sticker"],
            _ => &["media"],
        });
        self.picture.set_paintable(Some(&media::placeholder(size)));
        self.autoplay(media, &downloads::latest(&media.file));

        let has_full = Rc::new(Cell::new(false));
        let show = {
            let (picture, current, has_full) = (
                self.picture.clone(),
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
            let cached = media::texture(&image, size, {
                let image = image.clone();
                move || {
                    if let Some(texture) = media::texture(&image, size, || {}) {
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
        widgets.button.set_visible(false);
        widgets.chip.set_visible(false);
        widgets.progress.set_visible(false);
        return;
    }
    if media.kind == MediaKind::VideoNote {
        widgets.show_circle(media, file);
    }
    if matches!(media.kind, MediaKind::Animation | MediaKind::Video) {
        widgets.autoplay(media, file);
    }
    if media.kind.is_visual() {
        let plays = widgets.playback.borrow().is_some();
        let icon = match (media.kind, state) {
            (MediaKind::Animation | MediaKind::Video, MediaState::Open) if plays => None,
            (MediaKind::VideoNote, MediaState::Open) => {
                (player::is_open(file) && !is_playing).then_some("ggram-play-symbolic")
            }
            (MediaKind::Photo, _) if automatic::waits(media) => Some("ggram-download-symbolic"),
            (MediaKind::Photo | MediaKind::Sticker, _) => None,
            (MediaKind::Embed, _) => Some("ggram-play-symbolic"),
            (_, MediaState::Active) => Some("ggram-stop-symbolic"),
            (_, MediaState::Download) => Some("ggram-download-symbolic"),
            (_, MediaState::Open) => Some("ggram-play-symbolic"),
        };
        widgets.button.set_visible(icon.is_some());
        widgets.button.set_icon_name(icon);

        let chip = match media.kind {
            _ if is_active => transfer,
            MediaKind::Photo | MediaKind::Sticker => String::new(),
            MediaKind::Embed if media.duration == 0 => String::new(),
            MediaKind::Animation => gettext("GIF"),
            _ => format::format_duration(media.duration),
        };
        let is_gif_on = media.kind == MediaKind::Animation && plays && !is_active;
        widgets.chip.set_visible(!chip.is_empty() && !is_gif_on);
        widgets.chip.set_label(&chip);
        widgets.progress.set_visible(is_active);
        widgets.progress.set_fraction(media::progress(file));
        return;
    }

    let icon = match (media.kind, state) {
        (_, MediaState::Active) => "ggram-stop-symbolic",
        (MediaKind::Document, MediaState::Download) => "ggram-download-symbolic",
        (MediaKind::Document, MediaState::Open) => "document-open-symbolic",
        (_, MediaState::Open) if is_playing => "ggram-pause-symbolic",
        _ => "ggram-play-symbolic",
    };
    widgets.song_cover.set_icon(Some(icon));
    widgets
        .card_detail
        .set_label(if is_active { &transfer } else { &media.detail });
}

/// Hooks the media widgets up: the waveform's drawing and the clicks.
fn connect_media(widgets: &MediaContent) {
    let data = widgets.waveform_data.clone();
    widgets
        .waveform
        .set_draw_func(move |area, cr, width, height| {
            draw_waveform(area, cr, width, height, &data.borrow());
        });

    // A click on the picture opens the viewer; the card's button downloads, plays or opens.
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let (id, uncover) = (widgets.message_id.clone(), widgets.uncover.clone());
    let view = widgets.clone();
    click.connect_released(move |gesture, _, _, _| {
        if let Some(widget) = gesture.widget() {
            let is_picking = picking::is_on();
            if !is_picking && view.fetch_photo() {
                return;
            }
            let covered = uncover.borrow_mut().take_if(|_| !is_picking);
            let action = if covered.is_some() {
                "msg.media-uncovered"
            } else {
                "msg.open-media"
            };
            covered.into_iter().for_each(|uncover| uncover());
            let _ = widget.activate_action(action, Some(&id.get().to_variant()));
        }
    });
    widgets.picture_box.add_controller(click);
    media_drag::add_source(&widgets.picture_box, &widgets.media);
    media_drag::add_source(&widgets.card, &widgets.media);

    let id = widgets.message_id.clone();
    widgets.card_button.connect_clicked(move |button| {
        let _ = button.activate_action("msg.media-action", Some(&id.get().to_variant()));
    });
    let id = widgets.message_id.clone();
    widgets.transcribe.connect_clicked(move |button| {
        let _ = button.activate_action("msg.transcribe", Some(&id.get().to_variant()));
    });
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
