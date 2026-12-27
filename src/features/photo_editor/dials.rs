//! The sliders of light and color.

use gettextrs::gettext;
use relm4::gtk::{self, prelude::*};

use super::adjust::{Dial, Look};

pub struct Dials {
    pub root: gtk::ScrolledWindow,
    scales: Vec<(Dial, gtk::Scale, gtk::Label)>,
    reset: gtk::Button,
}

impl Dials {
    pub fn new(
        on_turn: impl Fn(Dial, f32) + Clone + 'static,
        on_reset: impl Fn() + 'static,
    ) -> Self {
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let scales = Dial::ALL.map(|dial| {
            let name = name_of(dial);
            let title = gtk::Label::builder()
                .label(&name)
                .xalign(0.0)
                .hexpand(true)
                .build();
            let value = gtk::Label::builder()
                .css_classes(["dim-label", "numeric"])
                .build();
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.set_margin_start(6);
            line.set_margin_end(6);
            line.append(&title);
            line.append(&value);

            let least = if dial.is_two_sided() { -1.0 } else { 0.0 };
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, least, 1.0, 0.01);
            scale.set_round_digits(2);
            scale.set_has_origin(!dial.is_two_sided());
            scale.update_property(&[gtk::accessible::Property::Label(&name)]);
            let on_turn = on_turn.clone();
            scale.connect_change_value(move |_, _, value| {
                let value = value.clamp(least, 1.0);
                on_turn(dial, (value * 100.0).round() as f32 / 100.0);
                gtk::glib::Propagation::Proceed
            });
            list.append(&line);
            list.append(&scale);
            (dial, scale, value)
        });
        let reset = gtk::Button::builder()
            .label(gettext("Reset"))
            .halign(gtk::Align::Center)
            .margin_top(6)
            .css_classes(["pill"])
            .build();
        reset.connect_clicked(move |_| on_reset());
        list.append(&reset);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(280)
            // The titles expand, the panel shouldn't.
            .hexpand(false)
            .child(&list)
            .build();
        Self {
            root,
            scales: scales.into(),
            reset,
        }
    }

    pub fn show(&self, look: &Look) {
        for (dial, scale, label) in &self.scales {
            let value = look.get(*dial);
            scale.set_value(value.into());
            let percent = (value * 100.0).round() as i32;
            let text = if percent > 0 && dial.is_two_sided() {
                format!("+{percent}")
            } else {
                percent.to_string()
            };
            label.set_label(&text);
        }
        self.reset.set_sensitive(*look != Look::default());
    }
}

fn name_of(dial: Dial) -> String {
    match dial {
        Dial::Enhance => gettext("Enhance"),
        Dial::Exposure => gettext("Brightness"),
        Dial::Contrast => gettext("Contrast"),
        Dial::Saturation => gettext("Saturation"),
        Dial::Warmth => gettext("Warmth"),
        Dial::Fade => gettext("Fade"),
        Dial::Highlights => gettext("Highlights"),
        Dial::Shadows => gettext("Shadows"),
        Dial::Vignette => gettext("Vignette"),
        Dial::Grain => gettext("Grain"),
        Dial::Sharpen => gettext("Sharpen"),
    }
}
