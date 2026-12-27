//! The page of a video: its picture, and one line of controls that hides while it plays.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

use super::film::{self, Film};
use crate::components::sound_controls::{Speed, Volume};
use crate::components::widgets::icon_button;
use crate::features::player;
use crate::libs::format::format_duration;

const IDLE: Duration = Duration::from_secs(2);

/// The page owns this.
struct Controls {
    root: glib::WeakRef<gtk::Overlay>,
    film: Rc<Film>,
    revealer: gtk::Revealer,
    play: gtk::Button,
    big_play: gtk::Button,
    time: gtk::Label,
    line: gtk::Scale,
    length: gtk::Label,
    full: gtk::Button,
    speed: Speed,
    volume: Volume,
    idle: RefCell<Option<glib::SourceId>>,
}

/// `first` shows until the video has a picture of its own.
pub fn page(
    film: &Rc<Film>,
    first: Option<&gdk::Paintable>,
    on_small_window: impl Fn() + 'static,
    on_full: Option<Rc<dyn Fn()>>,
) -> gtk::Widget {
    let root = gtk::Overlay::builder()
        .css_name("video")
        .child(&picture(film, first))
        .build();

    let numbers = || {
        gtk::Label::builder()
            .css_classes(["numeric"])
            .label("0:00")
            .build()
    };
    let play = icon_button("ggram-play-symbolic", &gettext("Play"));
    let line = seek_line(film);
    let small_window = icon_button("ggram-pip-symbolic", &gettext("Picture-in-Picture"));
    small_window.connect_clicked(move |_| on_small_window());
    let full = icon_button("ggram-full-screen-symbolic", &gettext("Full Screen"));
    full.set_visible(on_full.is_some());
    let speed_film = Rc::downgrade(film);
    let controls = Rc::new(Controls {
        film: film.clone(),
        revealer: gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .valign(gtk::Align::End)
            .reveal_child(true)
            .build(),
        play,
        big_play: big_button("ggram-play-symbolic", &gettext("Play")),
        time: numbers(),
        line,
        length: numbers(),
        full,
        speed: Speed::new(film::rate, move |rate| {
            film::store_rate(rate);
            if let Some(film) = speed_film.upgrade() {
                film.update_rate();
            }
        }),
        volume: Volume::new(
            gtk::Orientation::Vertical,
            gtk::PositionType::Top,
            player::set_volume,
        ),
        idle: RefCell::default(),
        root: root.downgrade(),
    });

    let bar = gtk::Box::builder()
        .css_name("controls")
        .css_classes(["osd", "video-controls"])
        .build();
    bar.append(&controls.play);
    bar.append(&controls.time);
    bar.append(&controls.line);
    bar.append(&controls.length);
    // A GIF has no sound, and nobody watches it faster.
    if !film.is_looped {
        bar.append(&controls.speed.button);
        bar.append(&controls.volume.root);
    }
    bar.append(&small_window);
    bar.append(&controls.full);
    if let Some(on_full) = on_full {
        let run = on_full.clone();
        controls.full.connect_clicked(move |_| run());
        let click = gtk::GestureClick::new();
        click.connect_pressed(move |click, presses, _, _| {
            if presses == 2 {
                click.set_state(gtk::EventSequenceState::Claimed);
                on_full();
            }
        });
        root.child()
            .inspect(|picture| picture.add_controller(click));
    }
    controls.revealer.set_child(Some(&bar));
    root.add_overlay(&controls.big_play);
    root.add_overlay(&controls.revealer);

    for button in [&controls.play, &controls.big_play] {
        let film = Rc::downgrade(film);
        button.connect_clicked(move |_| {
            if let Some(film) = film.upgrade() {
                film.toggle();
            }
        });
    }
    controls.follow(&root);
    controls.watch_pointer(&root, &bar);
    controls.refresh();
    root.connect_destroy(move |_| {
        let _ = &controls;
    });
    root.upcast()
}

/// The video over its first picture, as big as there is room.
pub fn picture(film: &Film, first: Option<&gdk::Paintable>) -> gtk::Overlay {
    let show = |paintable: Option<&gdk::Paintable>| {
        let picture = gtk::Picture::builder()
            .can_shrink(true)
            .content_fit(gtk::ContentFit::Contain)
            .can_target(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        picture.set_paintable(paintable);
        picture
    };
    let below = show(first);
    let video = show(Some(&film.paintable));
    // It is black until there is a frame.
    let has_frame = |paintable: &gdk::Paintable| paintable.intrinsic_width() > 0;
    video.set_opacity(if has_frame(&film.paintable) { 1.0 } else { 0.0 });
    let shown = video.downgrade();
    film.paintable
        .connect_invalidate_contents(move |paintable| {
            if let Some(video) = shown.upgrade()
                && video.opacity() == 0.0
                && has_frame(paintable)
            {
                video.set_opacity(1.0);
            }
        });
    let both = gtk::Overlay::builder().child(&below).build();
    both.add_overlay(&video);
    both
}

pub fn big_button(icon: &str, label: &str) -> gtk::Button {
    let button = icon_button(icon, label);
    button.set_css_classes(&["osd", "circular", "video-big"]);
    button.set_halign(gtk::Align::Center);
    button
}

pub fn seek_line(film: &Rc<Film>) -> gtk::Scale {
    let line = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    line.set_hexpand(true);
    line.set_valign(gtk::Align::Center);
    line.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Playback Position",
    ))]);
    let film = Rc::downgrade(film);
    line.connect_change_value(move |line, _, value| {
        let value = value.clamp(0.0, 1.0);
        line.set_value(value);
        if let Some(film) = film.upgrade() {
            film.seek(film.duration().mul_f64(value));
        }
        glib::Propagation::Stop
    });
    line
}

/// How much of the video is over, from 0 to 1.
pub fn fraction(film: &Film) -> f64 {
    let length = film.duration().as_secs_f64();
    if length > 0.0 {
        (film.position().as_secs_f64() / length).min(1.0)
    } else {
        0.0
    }
}

fn time_text(time: Duration) -> String {
    format_duration(i32::try_from(time.as_secs()).unwrap_or(0))
}

impl Controls {
    fn follow(self: &Rc<Self>, root: &gtk::Overlay) {
        let weak = Rc::downgrade(self);
        self.film.watch(move || {
            let Some(controls) = weak.upgrade() else {
                return false;
            };
            controls.refresh();
            true
        });
        // Songs and videos are as loud as each other, and only one of them plays.
        let weak = Rc::downgrade(self);
        player::observe(root, move |change| {
            if let Some(controls) = weak.upgrade()
                && change == player::Change::State
            {
                controls.film.update_volume();
                controls.volume.show(player::volume());
                if player::status() == player::Status::Playing {
                    controls.film.set_playing(false);
                }
            }
        });
        self.volume.show(player::volume());
    }

    fn refresh(self: &Rc<Self>) {
        let is_playing = self.film.is_playing();
        if self.big_play.is_visible() == is_playing {
            self.big_play.set_visible(!is_playing);
            let (icon, name) = if is_playing {
                ("ggram-pause-symbolic", gettext("Pause"))
            } else {
                ("ggram-play-symbolic", gettext("Play"))
            };
            self.play.set_icon_name(icon);
            self.play.set_tooltip_text(Some(&name));
            self.play
                .update_property(&[gtk::accessible::Property::Label(&name)]);
            self.speed.show(film::rate());
            self.wake();
        }
        self.show_full();
        if self.revealer.reveals_child() {
            self.time.set_label(&time_text(self.film.position()));
            self.length.set_label(&time_text(self.film.duration()));
            self.line.set_value(fraction(&self.film));
        }
    }

    /// The window may leave full screen without this button.
    fn show_full(&self) {
        let window = self.full.root().and_downcast::<gtk::Window>();
        let (icon, name) = if window.is_some_and(|window| window.is_fullscreen()) {
            (
                "ggram-full-screen-leave-symbolic",
                gettext("Leave Full Screen"),
            )
        } else {
            ("ggram-full-screen-symbolic", gettext("Full Screen"))
        };
        if self.full.icon_name().as_deref() != Some(icon) {
            self.full.set_icon_name(icon);
            self.full.set_tooltip_text(Some(&name));
            self.full
                .update_property(&[gtk::accessible::Property::Label(&name)]);
        }
    }

    fn watch_pointer(self: &Rc<Self>, root: &gtk::Overlay, bar: &gtk::Box) {
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        let last = std::cell::Cell::new((0.0, 0.0));
        motion.connect_motion(move |_, x, y| {
            // GTK tells of a pointer that rests, too, when something moves under it.
            if last.replace((x, y)) != (x, y)
                && let Some(controls) = weak.upgrade()
            {
                controls.wake();
            }
        });
        root.add_controller(motion);
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(controls) = weak.upgrade() {
                controls.wake();
            }
        });
        bar.add_controller(focus);
    }

    /// Shows the controls, and hides them again when nothing happens for a while.
    fn wake(self: &Rc<Self>) {
        self.revealer.set_reveal_child(true);
        self.show_full();
        self.set_cursor(None);
        if let Some(idle) = self.idle.take() {
            idle.remove();
        }
        if !self.film.is_playing() {
            return;
        }
        let weak = Rc::downgrade(self);
        let idle = glib::timeout_add_local_once(IDLE, move || {
            if let Some(controls) = weak.upgrade() {
                controls.idle.take();
                controls.sleep();
            }
        });
        self.idle.replace(Some(idle));
    }

    fn sleep(self: &Rc<Self>) {
        let has_popover = self.volume.is_open() || self.speed.button.is_active();
        let has_focus = self.revealer.focus_child().is_some()
            && (self.revealer.root().and_downcast::<gtk::Window>())
                .is_some_and(|window| window.gets_focus_visible());
        if has_popover || has_focus {
            return self.wake();
        }
        self.revealer.set_reveal_child(false);
        self.set_cursor(Some("none"));
    }

    fn set_cursor(&self, name: Option<&str>) {
        if let Some(root) = self.root.upgrade() {
            root.set_cursor_from_name(name);
        }
    }
}
