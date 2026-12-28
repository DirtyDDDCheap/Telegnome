//! Pictures and files of messages can be dragged to another chat, or to another app, which gets
//! the downloaded file. The chat takes files from everywhere.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, gio, graphene, gsk};
use tdlib_rs::types::File;

use crate::components::message_bubble::picking;
use crate::features::media::downloads::{self, latest};
use crate::features::media::{Media, MediaKind};

/// The longer side of the picture under the pointer.
const ICON_SIDE: f64 = 140.0;
const ICON_RADIUS: f32 = 10.0;

thread_local! {
    static OPEN_CHAT: Cell<Option<i64>> = const { Cell::new(None) };
    /// The chat that the current drag started in.
    static ORIGIN: Cell<Option<i64>> = const { Cell::new(None) };
}

pub fn set_open_chat(chat_id: Option<i64>) {
    OPEN_CHAT.set(chat_id);
}

/// A picture dropped where it comes from was most likely let go of.
fn is_at_origin() -> bool {
    ORIGIN.get().is_some() && ORIGIN.get() == OPEN_CHAT.get()
}

/// Makes `widget` a source of whatever file `media` holds when the drag starts.
pub fn add_source(widget: &impl IsA<gtk::Widget>, media: &Rc<RefCell<Option<Media>>>) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::COPY)
        .build();
    let media = media.clone();
    drag.connect_prepare(move |_, _, _| {
        if picking::is_on() {
            return None;
        }
        let path = file_to_drag(media.borrow().as_ref()?)?;
        let files = gdk::FileList::from_array(&[gio::File::for_path(path)]);
        Some(gdk::ContentProvider::for_value(&files.to_value()))
    });
    drag.connect_drag_begin(|source, _| {
        ORIGIN.set(OPEN_CHAT.get());
        if let Some((icon, width, height)) = source.widget().as_ref().and_then(icon) {
            source.set_icon(Some(&icon), width / 2, height / 2);
        }
    });
    drag.connect_drag_end(|_, _, _| ORIGIN.set(None));
    widget.add_controller(drag);
}

/// The full file, or the shown size of a photo whose full one isn't there yet.
fn file_to_drag(media: &Media) -> Option<PathBuf> {
    if matches!(
        media.kind,
        MediaKind::Sticker | MediaKind::Embed | MediaKind::Locked
    ) {
        return None;
    }
    let shown = media
        .image
        .as_ref()
        .filter(|_| media.kind == MediaKind::Photo);
    let path = local_path(&media.file).or_else(|| shown.and_then(local_path));
    if path.is_none() {
        // For the next try.
        downloads::download(&media.file);
    }
    path
}

fn local_path(file: &File) -> Option<PathBuf> {
    let local = latest(file).local;
    (local.is_downloading_completed && !local.path.is_empty()).then(|| local.path.into())
}

/// A small copy of the widget with round corners, and its size.
fn icon(widget: &gtk::Widget) -> Option<(gdk::Paintable, i32, i32)> {
    let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let scale = (ICON_SIDE / width.max(height)).min(1.0);
    let (width, height) = (width * scale, height * scale);
    let snapshot = gtk::Snapshot::new();
    let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, ICON_RADIUS));
    gtk::WidgetPaintable::new(Some(widget))
        .current_image()
        .snapshot(&snapshot, width, height);
    snapshot.pop();
    let icon = snapshot.to_paintable(None)?;
    Some((icon, width as i32, height as i32))
}

/// The files of a drop; folders can't be sent.
pub fn paths(value: &gtk::glib::Value) -> Vec<PathBuf> {
    let Ok(files) = value.get::<gdk::FileList>() else {
        return Vec::new();
    };
    let paths = files.files().into_iter().filter_map(|file| file.path());
    paths.filter(|path| path.is_file()).collect()
}

pub fn target() -> gtk::DropTarget {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    // Before the message box, which would take the files' names as text.
    target.set_propagation_phase(gtk::PropagationPhase::Capture);
    target
}

/// The card over a chat while files are dragged over it.
#[derive(Clone)]
pub struct DropCard {
    pub root: gtk::Revealer,
    can_drop: Rc<Cell<bool>>,
}

impl DropCard {
    pub fn new() -> Self {
        // xgettext doesn't look into the macro.
        let text = gettext("Drop Files Here to Send Them");
        relm4::view! {
            root = gtk::Revealer {
                set_transition_type: gtk::RevealerTransitionType::Crossfade,
                set_transition_duration: 150,
                set_can_target: false,

                gtk::Box {
                    add_css_class: "drop-card",
                    set_orientation: gtk::Orientation::Vertical,
                    set_spacing: 12,

                    gtk::Image {
                        set_icon_name: Some("ggram-attach-symbolic"),
                        set_pixel_size: 48,
                        set_vexpand: true,
                        set_valign: gtk::Align::End,
                    },
                    gtk::Label {
                        add_css_class: "title-4",
                        set_label: &text,
                        set_wrap: true,
                        set_justify: gtk::Justification::Center,
                        set_vexpand: true,
                        set_valign: gtk::Align::Start,
                    },
                },
            }
        }
        Self {
            root,
            can_drop: Rc::default(),
        }
    }

    pub fn set_can_drop(&self, can_drop: bool) {
        self.can_drop.set(can_drop);
    }

    /// Takes the files that are dropped anywhere on `area`.
    pub fn install(&self, area: &impl IsA<gtk::Widget>, on_drop: impl Fn(Vec<PathBuf>) + 'static) {
        let target = target();
        let card = self.clone();
        target.connect_enter(move |_, _, _| card.offer());
        let card = self.clone();
        // The chat under the pointer may change on the way.
        target.connect_motion(move |_, _, _| card.offer());
        let root = self.root.clone();
        target.connect_leave(move |_| root.set_reveal_child(false));
        let card = self.clone();
        target.connect_drop(move |_, value, _, _| {
            card.root.set_reveal_child(false);
            let paths = paths(value);
            let is_taken = !paths.is_empty() && !card.offer_is_empty();
            if is_taken {
                on_drop(paths);
            }
            is_taken
        });
        area.add_controller(target);
    }

    fn offer_is_empty(&self) -> bool {
        !self.can_drop.get() || is_at_origin()
    }

    fn offer(&self) -> gdk::DragAction {
        let is_empty = self.offer_is_empty();
        self.root.set_reveal_child(!is_empty);
        if is_empty {
            gdk::DragAction::empty()
        } else {
            gdk::DragAction::COPY
        }
    }
}
