//! The round video message that plays, in a corner of the window while its message is out of
//! sight.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;
use tdlib_rs::types::File;

use super::{Status, screen};
use crate::components::widgets::icon_button;

const SIDE: i32 = 200;
const EDGE: i32 = 16;
/// Clear of the header with the player's card below it, and of the message box.
const TOP: i32 = 128;
const BOTTOM: i32 = 88;
/// What each further card above the chat takes.
const CARD: i32 = 56;
const DRAG_START: f64 = 4.0;
const SNAP_MS: u32 = 220;

/// The part of the window that shows the chat, and its classes while a card lies over it.
struct Cards {
    chat: gtk::Overlay,
    classes: &'static [&'static str],
}

thread_local! {
    static CARDS: RefCell<Option<Cards>> = const { RefCell::new(None) };
}

struct Floating {
    stage: gtk::Overlay,
    revealer: gtk::Revealer,
    picture: gtk::Picture,
    ring: gtk::DrawingArea,
    file: RefCell<Option<File>>,
    /// Whether it rests at the right, and at the bottom.
    corner: Cell<(bool, bool)>,
    /// Where it was when a drag began.
    origin: Cell<(f64, f64)>,
}

/// Rests below the cards over the main window's `chat`, the first one, which has one of the
/// classes for each. Goes before `install`.
pub fn keep_below_cards(chat: &gtk::Overlay, classes: &'static [&'static str]) {
    let chat = chat.clone();
    CARDS.with_borrow_mut(|cards| {
        cards.get_or_insert(Cards { chat, classes });
    });
}

fn top() -> i32 {
    let count = |cards: &Cards| {
        let is_shown = |class: &&&str| cards.chat.is_mapped() && cards.chat.has_css_class(class);
        cards.classes.iter().filter(is_shown).count() as i32
    };
    TOP + CARD * CARDS.with_borrow(|cards| cards.as_ref().map_or(0, count))
}

/// Shows itself over `stage`.
pub fn install(stage: &gtk::Overlay) {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .build();
    let ring = screen::ring();
    ring.set_visible(true);
    let close = icon_button("ggram-close-symbolic", &gettext("Close"));
    close.set_css_classes(&["osd", "circular", "floating-close"]);
    close.set_halign(gtk::Align::End);
    close.set_valign(gtk::Align::Start);
    close.connect_clicked(|_| super::stop());
    let circle = gtk::Overlay::builder()
        .child(&picture)
        .css_classes(["floating-video"])
        .overflow(gtk::Overflow::Hidden)
        .width_request(SIDE)
        .height_request(SIDE)
        .build();
    circle.add_overlay(&ring);
    // Not in the circle, which cuts off its corners.
    let whole = gtk::Overlay::builder().child(&circle).build();
    whole.add_overlay(&close);
    let revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::Crossfade)
        .child(&whole)
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .visible(false)
        .build();
    revealer.connect_child_revealed_notify(|revealer| {
        if !revealer.is_child_revealed() {
            revealer.set_visible(false);
        }
    });
    stage.add_overlay(&revealer);

    let floating = Rc::new(Floating {
        stage: stage.clone(),
        revealer,
        picture,
        ring,
        file: RefCell::default(),
        corner: Cell::new((true, false)),
        origin: Cell::default(),
    });
    floating.rest();
    floating.watch_pointer(&circle);
    CARDS.with_borrow(|cards| {
        let Some(Cards { chat, .. }) = cards else {
            return;
        };
        let moved = floating.clone();
        chat.connect_css_classes_notify(move |_| moved.settle());
        let moved = floating.clone();
        chat.connect_map(move |_| moved.settle());
        let moved = floating.clone();
        chat.connect_unmap(move |_| moved.settle());
    });
    super::observe(stage, move |_| floating.refresh());
}

impl Floating {
    fn refresh(&self) {
        let is_open = matches!(super::status(), Status::Playing | Status::Paused);
        let track = super::track().filter(|track| track.is_video && is_open);
        let file = track
            .map(|track| track.file)
            .filter(|file| !screen::is_seen(file.id));
        let shown = self.file.borrow().as_ref().map(|file| file.id);
        if shown == file.as_ref().map(|file| file.id) {
            return;
        }
        match &file {
            Some(file) => {
                screen::show_on(file, &self.picture, &self.ring);
                self.revealer.set_visible(true);
            }
            None => screen::leave(&self.picture),
        }
        self.revealer.set_reveal_child(file.is_some());
        self.file.replace(file);
    }

    /// Keeps to its corner, whatever becomes of the window's size.
    fn rest(&self) {
        let (is_right, is_bottom) = self.corner.get();
        let align = |is_end| {
            if is_end {
                gtk::Align::End
            } else {
                gtk::Align::Start
            }
        };
        let widget = &self.revealer;
        widget.set_halign(align(is_right));
        widget.set_valign(align(is_bottom));
        widget.set_margin_start(EDGE);
        widget.set_margin_end(EDGE);
        widget.set_margin_top(top());
        widget.set_margin_bottom(BOTTOM);
    }

    /// The cards above the chat came or went.
    fn settle(&self) {
        if !self.is_moving() {
            self.rest();
        }
    }

    /// Dragged, or on its way into a corner.
    fn is_moving(&self) -> bool {
        self.revealer.margin_end() == 0
    }

    /// Where a corner is, from the window's top left one.
    fn place_of(&self, (is_right, is_bottom): (bool, bool)) -> (f64, f64) {
        let x = if is_right {
            self.stage.width() - SIDE - EDGE
        } else {
            EDGE
        };
        let y = if is_bottom {
            self.stage.height() - SIDE - BOTTOM
        } else {
            top()
        };
        (f64::from(x.max(0)), f64::from(y.max(0)))
    }

    fn move_to(&self, (x, y): (f64, f64)) {
        let widget = &self.revealer;
        widget.set_halign(gtk::Align::Start);
        widget.set_valign(gtk::Align::Start);
        let keep = |at: f64, room: i32| at.clamp(0.0, f64::from((room - SIDE).max(0))) as i32;
        widget.set_margin_start(keep(x, self.stage.width()));
        widget.set_margin_top(keep(y, self.stage.height()));
        widget.set_margin_end(0);
        widget.set_margin_bottom(0);
    }

    /// A drag moves it, a click pauses it.
    fn watch_pointer(self: &Rc<Self>, circle: &gtk::Overlay) {
        let drag = gtk::GestureDrag::new();
        let floating = self.clone();
        drag.connect_drag_begin(move |_, _, _| {
            floating
                .origin
                .set(floating.place_of(floating.corner.get()));
        });
        let floating = self.clone();
        drag.connect_drag_update(move |drag, _, _| {
            // The circle moves with the pointer: only the window stands still.
            if let Some((x, y)) = floating.pulled(drag) {
                floating.move_to((x, y));
            }
        });
        let floating = self.clone();
        drag.connect_drag_end(move |drag, x, y| {
            if floating.is_moving() {
                floating.snap();
            } else if x.hypot(y) < DRAG_START {
                drag.set_state(gtk::EventSequenceState::Claimed);
                super::toggle();
            }
        });
        circle.add_controller(drag);
    }

    /// Where the drag has taken the circle.
    fn pulled(&self, drag: &gtk::GestureDrag) -> Option<(f64, f64)> {
        let (start_x, start_y) = drag.start_point()?;
        let (by_x, by_y) = drag.offset()?;
        let at = gtk::graphene::Point::new((start_x + by_x) as f32, (start_y + by_y) as f32);
        let at = drag.widget()?.compute_point(&self.stage, &at)?;
        let (x, y) = (f64::from(at.x()) - start_x, f64::from(at.y()) - start_y);
        let (from_x, from_y) = self.origin.get();
        (self.is_moving() || (x - from_x).hypot(y - from_y) >= DRAG_START).then_some((x, y))
    }

    /// Glides into the nearest corner.
    fn snap(self: &Rc<Self>) {
        let widget = &self.revealer;
        let from = (
            f64::from(widget.margin_start()),
            f64::from(widget.margin_top()),
        );
        let middle = f64::from(SIDE) / 2.0;
        self.corner.set((
            from.0 + middle > f64::from(self.stage.width()) / 2.0,
            from.1 + middle > f64::from(self.stage.height()) / 2.0,
        ));
        let to = self.place_of(self.corner.get());
        let floating = self.clone();
        let target = adw::CallbackAnimationTarget::new(move |done| {
            let between = |from: f64, to: f64| from + (to - from) * done;
            floating.move_to((between(from.0, to.0), between(from.1, to.1)));
        });
        let animation = adw::TimedAnimation::builder()
            .widget(&self.stage)
            .value_from(0.0)
            .value_to(1.0)
            .duration(SNAP_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        let floating = self.clone();
        animation.connect_done(move |_| floating.rest());
        animation.play();
    }
}
