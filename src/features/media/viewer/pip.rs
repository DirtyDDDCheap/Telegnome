//! A video in a small window of its own, beside other work.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

use super::film::Film;
use super::video::{big_button, fraction, picture, seek_line};
use super::{Gallery, Item};
use crate::components::widgets::icon_button;
use crate::features::player;

/// Not translated: Wayland has no windows that stay on top by themselves, and the GNOME
/// extensions that do it know the browsers' windows by this title.
const TITLE: &str = "Picture-in-Picture";
/// The shorter side at first, and at least.
const SIDE: f64 = 250.0;
const MIN_SIDE: i32 = 120;
const DRAG_START: f64 = 4.0;
const LEAVE_DELAY: Duration = Duration::from_millis(300);

struct Small {
    window: adw::Window,
    film: Rc<Film>,
    gallery: Gallery,
    item: Item,
    /// Another video plays in the viewer meanwhile.
    is_held: Cell<bool>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Small>>> = const { RefCell::new(None) };
}

/// The window takes the video as it is, playing or not.
pub(super) fn present(film: Rc<Film>, gallery: Gallery, item: Item) {
    close();
    let (width, height) = size_of(item.media.natural);
    let window = adw::Window::builder()
        .title(TITLE)
        .default_width(width)
        .default_height(height)
        .width_request(MIN_SIDE)
        .height_request(MIN_SIDE)
        .css_classes(["pip"])
        .build();
    window.set_application(Some(&relm4::main_application()));

    let play = big_button("ggram-pause-symbolic", &gettext("Pause"));
    let back = corner_button("ggram-pip-out-symbolic", &gettext("Back to Telegnome"));
    back.set_halign(gtk::Align::Start);
    let shut = corner_button("ggram-close-symbolic", &gettext("Close"));
    shut.set_halign(gtk::Align::End);
    let line = seek_line(&film);
    line.set_valign(gtk::Align::End);
    line.add_css_class("pip-line");

    let buttons = gtk::Overlay::builder()
        .child(&gtk::Box::default())
        .css_classes(["pip-buttons"])
        .build();
    for widget in [
        play.upcast_ref::<gtk::Widget>(),
        back.upcast_ref(),
        shut.upcast_ref(),
        line.upcast_ref(),
    ] {
        buttons.add_overlay(widget);
    }
    let revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::Crossfade)
        .child(&buttons)
        .build();
    let root = picture(&film, None);
    root.add_overlay(&revealer);
    window.set_content(Some(&root));

    let toggled = Rc::downgrade(&film);
    play.connect_clicked(move |_| {
        if let Some(film) = toggled.upgrade() {
            film.toggle();
        }
    });
    back.connect_clicked(|_| go_back());
    shut.connect_clicked(|_| close());
    window.connect_close_request(|_| {
        OPEN.take();
        glib::Propagation::Proceed
    });
    add_hover(&root, &revealer);
    add_moving(&root);
    add_keys(&window, &film);

    let shown = (play.downgrade(), line.downgrade(), Rc::downgrade(&film));
    let refresh = move || {
        let (Some(play), Some(line), Some(film)) =
            (shown.0.upgrade(), shown.1.upgrade(), shown.2.upgrade())
        else {
            return false;
        };
        play.set_icon_name(if film.is_playing() {
            "ggram-pause-symbolic"
        } else {
            "ggram-play-symbolic"
        });
        line.set_value(fraction(&film));
        true
    };
    refresh();
    film.watch(refresh);
    let heard = Rc::downgrade(&film);
    player::observe(&root, move |change| {
        if let Some(film) = heard.upgrade().filter(|_| change == player::Change::State) {
            film.update_volume();
            if player::status() == player::Status::Playing {
                film.set_playing(false);
            }
        }
    });

    window.present();
    OPEN.set(Some(Rc::new(Small {
        window,
        film,
        gallery,
        item,
        is_held: Cell::default(),
    })));
}

/// As large as it takes for the shorter side to be `SIDE`.
fn size_of((width, height): (i32, i32)) -> (i32, i32) {
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let scale = SIDE / width.min(height);
    // A strip would reach over the whole screen.
    let limit = |side: f64| (side * scale).min(SIDE * 2.5).round() as i32;
    (limit(width), limit(height))
}

fn corner_button(icon: &str, label: &str) -> gtk::Button {
    let button = icon_button(icon, label);
    button.set_css_classes(&["osd", "circular", "pip-corner"]);
    button.set_valign(gtk::Align::Start);
    button
}

fn add_hover(root: &gtk::Overlay, revealer: &gtk::Revealer) {
    let motion = gtk::EventControllerMotion::new();
    let shown = revealer.downgrade();
    motion.connect_enter(move |_, _, _| {
        if let Some(revealer) = shown.upgrade() {
            revealer.set_reveal_child(true);
        }
    });
    let shown = revealer.downgrade();
    motion.connect_leave(move |motion| {
        let (motion, shown) = (motion.clone(), shown.clone());
        glib::timeout_add_local_once(LEAVE_DELAY, move || {
            if let Some(revealer) = shown.upgrade().filter(|_| !motion.contains_pointer()) {
                revealer.set_reveal_child(false);
            }
        });
    });
    root.add_controller(motion);
}

/// The window moves by any place without a button.
fn add_moving(root: &gtk::Overlay) {
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_update(|drag, x, y| {
        if x.hypot(y) < DRAG_START {
            return;
        }
        let toplevel = (drag.widget())
            .and_then(|widget| widget.native())
            .and_then(|native| native.surface())
            .and_downcast::<gdk::Toplevel>();
        if let (Some(toplevel), Some(device), Some((x, y))) =
            (toplevel, drag.device(), drag.start_point())
        {
            drag.set_state(gtk::EventSequenceState::Claimed);
            let button = drag.current_button() as i32;
            toplevel.begin_move(&device, button, x, y, drag.current_event_time());
            drag.reset();
        }
    });
    root.add_controller(drag);
}

fn add_keys(window: &adw::Window, film: &Rc<Film>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let film = Rc::downgrade(film);
    keys.connect_key_pressed(move |_, key, _, _| {
        match key {
            gdk::Key::Escape => close(),
            gdk::Key::space => {
                if let Some(film) = film.upgrade() {
                    film.toggle();
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

/// Stops the video.
pub fn close() {
    if let Some(small) = OPEN.take() {
        small.film.set_playing(false);
        small.window.close();
    }
}

/// The video of a file, back from its small window.
pub(super) fn take(file_id: i32) -> Option<Rc<Film>> {
    let is_it = OPEN.with_borrow(|open| {
        let small = open.as_ref()?;
        Some(small.film.file_id == file_id)
    });
    if is_it != Some(true) {
        return None;
    }
    let small = OPEN.take()?;
    small.window.close();
    Some(small.film.clone())
}

/// Goes on in the viewer, over the main window.
fn go_back() {
    let Some((gallery, item)) = OPEN.with_borrow(|open| {
        let small = open.as_ref()?;
        Some((small.gallery.clone(), small.item.clone()))
    }) else {
        return;
    };
    let windows = relm4::main_application().windows();
    let main = (windows.into_iter()).find_map(|it| it.downcast::<adw::ApplicationWindow>().ok());
    let stage = main.as_ref().and_then(|window| window.content());
    if let (Some(main), Some(stage)) = (main, stage) {
        main.present();
        super::open(&stage, gallery, item);
    }
}

/// Pauses while the viewer plays another video, and goes on after it.
pub(super) fn hold(is_held: bool) {
    let Some(small) = OPEN.with_borrow(Clone::clone) else {
        return;
    };
    if is_held && small.film.is_playing() {
        small.is_held.set(true);
        small.film.set_playing(false);
    } else if !is_held && small.is_held.take() {
        small.film.set_playing(true);
    }
}

/// A deleted message takes its video along.
pub fn forget(chat_id: i64, message_ids: &[i64]) {
    let is_gone = OPEN.with_borrow(|open| {
        open.as_ref().is_some_and(|small| {
            matches!(small.gallery, Gallery::Chat(id) if id == chat_id)
                && message_ids.contains(&small.item.id)
        })
    });
    if is_gone {
        close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shorter_side_counts() {
        assert_eq!(size_of((1920, 1080)), (444, 250));
        assert_eq!(size_of((1080, 1920)), (250, 444));
        assert_eq!(size_of((4000, 100)), (625, 250));
        assert_eq!(size_of((0, 0)), (250, 250));
    }
}
