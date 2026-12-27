//! Where the picture of a round video message shows while it plays with its sound: in the
//! message itself.

use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, TAU};

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, graphene};
use tdlib_rs::types::File;

use crate::features::media::VIDEO_NOTE_SIZE;

const RING_WIDTH: f64 = 3.0;

struct Screen {
    file_id: i32,
    picture: glib::WeakRef<gtk::Picture>,
    ring: glib::WeakRef<gtk::DrawingArea>,
}

#[derive(Default)]
struct Screens {
    list: RefCell<Vec<Screen>>,
    last: RefCell<Option<gdk::Paintable>>,
    played: Cell<f64>,
}

thread_local! {
    static SCREENS: Screens = Screens::default();
}

/// `picture` shows the video of `file` from now on, `ring` how much of it was played.
pub fn show_on(file: &File, picture: &gtk::Picture, ring: &gtk::DrawingArea) {
    leave(picture);
    SCREENS.with(|screens| {
        screens.list.borrow_mut().push(Screen {
            file_id: file.id,
            picture: picture.downgrade(),
            ring: ring.downgrade(),
        });
        // It is paused, maybe: then no other picture follows.
        let last = screens.last.borrow().clone();
        if let Some(last) = last {
            picture.set_paintable(Some(&last));
        }
    });
    ring.queue_draw();
}

pub fn leave(picture: &gtk::Picture) {
    SCREENS.with(|screens| {
        screens.list.borrow_mut().retain(|screen| {
            screen
                .picture
                .upgrade()
                .is_some_and(|shown| shown != *picture)
        });
    });
}

/// Whether `picture` shows the video that plays.
pub fn is_on(picture: &gtk::Picture) -> bool {
    SCREENS.with(|screens| {
        let list = screens.list.borrow();
        list.iter()
            .any(|screen| screen.picture.upgrade().as_ref() == Some(picture))
    })
}

/// Whether a message in a list shows the video, for the most part.
pub(super) fn is_seen(file_id: i32) -> bool {
    let is_in_sight = |picture: &gtk::Picture| {
        let Some(list) = picture.ancestor(gtk::ScrolledWindow::static_type()) else {
            return false;
        };
        let room = f64::from(list.height());
        picture.is_mapped()
            && picture.compute_bounds(&list).is_some_and(|bounds| {
                let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
                let hidden = (-top).max(0.0) + (top + height - room).max(0.0);
                hidden < height / 3.0
            })
    };
    SCREENS.with(|screens| {
        let list = screens.list.borrow();
        list.iter()
            .filter(|screen| screen.file_id == file_id)
            .filter_map(|screen| screen.picture.upgrade())
            .any(|picture| is_in_sight(&picture))
    })
}

pub(super) fn show(file_id: i32, texture: &gdk::Texture, played: f64) {
    // As big as the message reserves, whatever the video measures: its row must not change.
    let side = VIDEO_NOTE_SIZE as f32;
    let size = graphene::Size::new(side, side);
    let snapshot = gtk::Snapshot::new();
    snapshot.append_texture(texture, &graphene::Rect::new(0.0, 0.0, side, side));
    let Some(paintable) = snapshot.to_paintable(Some(&size)) else {
        return;
    };
    SCREENS.with(|screens| {
        screens.played.set(played);
        let shown: Vec<_> = screens
            .list
            .borrow()
            .iter()
            .filter(|screen| screen.file_id == file_id)
            .map(|screen| (screen.picture.upgrade(), screen.ring.upgrade()))
            .collect();
        for (picture, ring) in shown {
            if let Some(picture) = picture {
                picture.set_paintable(Some(&paintable));
            }
            if let Some(ring) = ring {
                ring.queue_draw();
            }
        }
        screens.last.replace(Some(paintable));
    });
}

pub(super) fn clear() {
    SCREENS.with(|screens| {
        screens.last.take();
        screens.played.set(0.0);
    });
}

pub fn ring() -> gtk::DrawingArea {
    let ring = gtk::DrawingArea::builder()
        .css_classes(["video-ring"])
        .can_target(false)
        .visible(false)
        .build();
    ring.set_draw_func(|ring, cr, width, height| {
        let played = SCREENS.with(|screens| screens.played.get());
        draw_ring(ring, cr, (width, height), RING_WIDTH, played);
    });
    ring
}

/// A share of a circle from the top, in the widget's colour.
pub fn draw_ring(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    (width, height): (i32, i32),
    line: f64,
    share: f64,
) {
    let color = area.color();
    cr.set_source_rgba(
        color.red().into(),
        color.green().into(),
        color.blue().into(),
        color.alpha().into(),
    );
    cr.set_line_width(line);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.arc(
        f64::from(width) / 2.0,
        f64::from(height) / 2.0,
        (f64::from(width.min(height)) - line) / 2.0,
        -FRAC_PI_2,
        share.clamp(0.0, 1.0) * TAU - FRAC_PI_2,
    );
    let _ = cr.stroke();
}
