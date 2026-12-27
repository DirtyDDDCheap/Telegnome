//! The speed and volume buttons, under a video as well as on the player's card.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use crate::components::widgets::icon_button;

/// The slowest and the fastest speed.
pub const RATES: (f64, f64) = (0.2, 2.5);

const LINE: i32 = 180;
const COLUMN: i32 = 120;
const VOLUME_STEP: f64 = 0.05;
/// What a muted sound comes back to, if it wasn't muted here.
const VOLUME_AGAIN: f64 = 0.8;
/// The pointer needs a moment from the button to the slider.
const LEAVE_DELAY: Duration = Duration::from_millis(300);

pub struct Speed {
    pub button: gtk::MenuButton,
    label: gtk::Label,
}

impl Speed {
    pub fn new(rate: fn() -> f64, set_rate: impl Fn(f64) + 'static) -> Self {
        // Not the button's own label, which comes with an arrow.
        let label = gtk::Label::new(None);
        let shown = label.clone();
        let set_rate = Rc::new(move |rate| {
            set_rate(rate);
            show_rate(&shown, rate);
        });
        let name = gettext("Playback Speed");
        let scale = scale(gtk::Orientation::Horizontal, RATES, 0.1, &name);
        scale.add_mark(1.0, gtk::PositionType::Bottom, None);
        scale.connect_change_value({
            let set_rate = set_rate.clone();
            move |scale, _, value| {
                // In steps, or no speed is ever exactly the normal one.
                let value = ((value * 10.0).round() / 10.0).clamp(RATES.0, RATES.1);
                scale.set_value(value);
                set_rate(value);
                glib::Propagation::Stop
            }
        });
        let reset = gtk::Button::builder()
            .label(gettext("Set to Default"))
            .css_classes(["flat"])
            .build();
        reset.connect_clicked({
            let scale = scale.downgrade();
            move |_| {
                set_rate(1.0);
                if let Some(scale) = scale.upgrade() {
                    scale.set_value(1.0);
                }
            }
        });
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        content.append(&scale);
        content.append(&reset);

        let button = popover_button(&content, &name);
        button.add_css_class("speed-button");
        button.set_child(Some(&label));
        if let Some(popover) = button.popover() {
            popover.connect_show(move |_| scale.set_value(rate()));
        }
        Self { button, label }
    }

    pub fn show(&self, rate: f64) {
        show_rate(&self.label, rate);
    }
}

fn show_rate(label: &gtk::Label, rate: f64) {
    label.set_label(&format!("{rate:.1}×"));
    if rate == 1.0 {
        label.add_css_class("dimmed");
    } else {
        label.remove_css_class("dimmed");
    }
}

/// Its slider comes up under the pointer; a click mutes.
#[derive(Clone)]
pub struct Volume {
    pub root: gtk::Box,
    button: gtk::Button,
    scale: gtk::Scale,
    popover: gtk::Popover,
}

impl Volume {
    /// `side` is where the slider comes up.
    pub fn new(
        orientation: gtk::Orientation,
        side: gtk::PositionType,
        set_volume: fn(f64),
    ) -> Self {
        let name = gettext("Volume");
        let button = icon_button("ggram-volume-symbolic", &name);
        // The slider says it better, and would lie under it.
        button.set_tooltip_text(None);
        let scale = scale(orientation, (0.0, 1.0), VOLUME_STEP, &name);
        scale.connect_change_value(move |scale, _, value| {
            let value = value.clamp(0.0, 1.0);
            scale.set_value(value);
            set_volume(value);
            glib::Propagation::Stop
        });
        let popover = gtk::Popover::builder()
            .child(&scale)
            .autohide(false)
            .position(side)
            .build();
        // On the button it would take the button's clicks.
        let root = gtk::Box::default();
        root.append(&button);
        popover.set_parent(&root);
        let child = popover.downgrade();
        root.connect_destroy(move |_| {
            if let Some(popover) = child.upgrade() {
                popover.unparent();
            }
        });

        let volume = Self {
            root,
            button,
            scale,
            popover,
        };
        volume.add_hover();
        volume.add_click(set_volume);
        volume.add_wheel(set_volume);
        volume
    }

    pub fn show(&self, volume: f64) {
        self.button.set_icon_name(if volume == 0.0 {
            "ggram-volume-off-symbolic"
        } else {
            "ggram-volume-symbolic"
        });
        self.scale.set_value(volume);
    }

    pub fn is_open(&self) -> bool {
        self.popover.is_visible()
    }

    fn add_hover(&self) {
        let motion = gtk::EventControllerMotion::new();
        // The popover is a surface of its own, and the pointer in it counts as well.
        motion.set_propagation_limit(gtk::PropagationLimit::None);
        let popover = self.popover.downgrade();
        motion.connect_enter(move |_, _, _| {
            if let Some(popover) = popover.upgrade() {
                popover.popup();
            }
        });
        let popover = self.popover.downgrade();
        motion.connect_leave(move |motion| {
            let (motion, popover) = (motion.clone(), popover.clone());
            glib::timeout_add_local_once(LEAVE_DELAY, move || {
                if let Some(popover) = popover.upgrade().filter(|_| !motion.contains_pointer()) {
                    popover.popdown();
                }
            });
        });
        self.root.add_controller(motion);
    }

    fn add_click(&self, set_volume: fn(f64)) {
        let before = Cell::new(VOLUME_AGAIN);
        let (popover, scale) = (self.popover.downgrade(), self.scale.downgrade());
        self.button.connect_clicked(move |_| {
            let (Some(popover), Some(scale)) = (popover.upgrade(), scale.upgrade()) else {
                return;
            };
            // From the keyboard, or with a finger.
            if !popover.is_visible() {
                popover.popup();
                scale.grab_focus();
            } else if scale.value() == 0.0 {
                set_volume(before.get());
            } else {
                before.set(scale.value());
                set_volume(0.0);
            }
        });

        let focus = gtk::EventControllerFocus::new();
        let popover = self.popover.downgrade();
        focus.connect_leave(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        self.scale.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        let button = self.button.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| match button.upgrade() {
            Some(button) if key == gtk::gdk::Key::Escape => {
                button.grab_focus();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.scale.add_controller(keys);
    }

    fn add_wheel(&self, set_volume: fn(f64)) {
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let scale = self.scale.downgrade();
        wheel.connect_scroll(move |_, _, dy| {
            if let Some(scale) = scale.upgrade() {
                set_volume((scale.value() - dy * VOLUME_STEP).clamp(0.0, 1.0));
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(wheel);
    }
}

fn scale(orientation: gtk::Orientation, range: (f64, f64), step: f64, name: &str) -> gtk::Scale {
    let scale = gtk::Scale::with_range(orientation, range.0, range.1, step);
    if orientation == gtk::Orientation::Horizontal {
        scale.set_width_request(LINE);
    } else {
        scale.set_height_request(COLUMN);
        scale.set_inverted(true);
    }
    scale.update_property(&[gtk::accessible::Property::Label(name)]);
    scale
}

pub fn popover_button(content: &impl IsA<gtk::Widget>, name: &str) -> gtk::MenuButton {
    let popover = gtk::Popover::builder().child(content).build();
    let button = gtk::MenuButton::builder()
        .popover(&popover)
        .valign(gtk::Align::Center)
        .tooltip_text(name)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}
