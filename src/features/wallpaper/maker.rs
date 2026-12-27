//! Makes a wallpaper of one's own: up to four colors, and one of Telegram's drawings on them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{BackgroundFill, BackgroundType};
use tdlib_rs::types::{
    Background, BackgroundFillFreeformGradient, BackgroundFillGradient, BackgroundFillSolid,
    BackgroundTypeFill, BackgroundTypePattern,
};

use super::backdrop::{Backdrop, Look};
use super::{fill, rgb, rgba};
use crate::components::widgets::icon_button;

const MOST_COLORS: usize = 4;
/// What a new color starts as: Telegram's own first gradient.
const COLORS: [i32; MOST_COLORS] = [0xdb_dd_bb, 0x6b_a5_87, 0xd5_d8_8d, 0x88_b8_84];
const SWATCH: i32 = 22;
const TURN: i32 = 45;
const PATTERN_TILE: (i32, i32) = (52, 76);
/// A drawing is made again after the slider rests for a moment.
const REST: Duration = Duration::from_millis(120);

#[derive(Clone)]
pub struct Draft {
    colors: Vec<i32>,
    /// Of a gradient of two colors, in degrees.
    angle: i32,
    pattern: Option<Background>,
    /// In percent.
    strength: i32,
    /// Black, with the colors only in the drawing.
    is_inverted: bool,
}

impl Draft {
    /// To start from nothing.
    pub fn new(pattern: Option<Background>) -> Self {
        Self {
            colors: COLORS.to_vec(),
            angle: 0,
            pattern,
            strength: 50,
            is_inverted: super::is_dark(),
        }
    }

    /// To start from a background; `None` for a photo.
    pub fn of(background: &Background) -> Option<Self> {
        let (fill, pattern) = match &background.r#type {
            BackgroundType::Fill(plain) => (&plain.fill, None),
            BackgroundType::Pattern(drawn) => (&drawn.fill, Some(drawn)),
            BackgroundType::Wallpaper(_) | BackgroundType::ChatTheme(_) => return None,
        };
        Some(Self {
            colors: fill::colors(fill),
            angle: match fill {
                BackgroundFill::Gradient(gradient) => gradient.rotation_angle,
                _ => 0,
            },
            pattern: pattern.map(|_| background.clone()),
            strength: pattern.map_or(50, |pattern| pattern.intensity),
            is_inverted: pattern.is_some_and(|pattern| pattern.is_inverted),
        })
    }

    fn fill(&self) -> BackgroundFill {
        match *self.colors {
            [color] => BackgroundFill::Solid(BackgroundFillSolid { color }),
            [top_color, bottom_color] => BackgroundFill::Gradient(BackgroundFillGradient {
                top_color,
                bottom_color,
                rotation_angle: self.angle,
            }),
            _ => BackgroundFill::FreeformGradient(BackgroundFillFreeformGradient {
                colors: self.colors.clone(),
            }),
        }
    }

    /// Plain colors have the id 0: Telegram knows only the drawings by their ids.
    pub fn background(&self) -> Background {
        let fill = self.fill();
        match &self.pattern {
            Some(pattern) => Background {
                r#type: BackgroundType::Pattern(BackgroundTypePattern {
                    fill,
                    intensity: self.strength,
                    is_inverted: self.is_inverted,
                    is_moving: false,
                }),
                ..pattern.clone()
            },
            None => Background {
                id: 0,
                is_default: false,
                is_dark: false,
                name: String::new(),
                document: None,
                r#type: BackgroundType::Fill(BackgroundTypeFill { fill }),
            },
        }
    }
}

struct Maker {
    draft: RefCell<Draft>,
    colors: gtk::Box,
    turn: gtk::Button,
    fewer: gtk::Button,
    more: gtk::Button,
    /// What only a drawing has.
    pattern_rows: [gtk::Widget; 2],
    tiles: RefCell<Vec<(Option<i64>, gtk::Button)>>,
    wait: Cell<Option<glib::SourceId>>,
    on_change: Box<dyn Fn(&Draft)>,
}

/// Adds the controls to a list. `patterns` are the drawings to pick from.
pub fn add_controls(
    list: &gtk::ListBox,
    draft: Draft,
    patterns: &[Background],
    on_change: impl Fn(&Draft) + 'static,
) {
    let colors = gtk::Box::builder().spacing(8).build();
    let button = |icon: &str, label: &str| {
        let button = icon_button(icon, label);
        button.set_valign(gtk::Align::Center);
        button
    };
    let turn = button("ggram-rotate-symbolic", &gettext("Rotate"));
    let fewer = button("list-remove-symbolic", &gettext("Remove Color"));
    let more = button("list-add-symbolic", &gettext("Add Color"));
    let color_row = adw::ActionRow::builder().title(gettext("Colors")).build();
    for widget in [
        colors.upcast_ref::<gtk::Widget>(),
        turn.upcast_ref(),
        fewer.upcast_ref(),
        more.upcast_ref(),
    ] {
        color_row.add_suffix(widget);
    }

    let strength = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    strength.set_value(f64::from(draft.strength));
    strength.set_width_request(170);
    strength.set_valign(gtk::Align::Center);
    let strength_label = gettext("Pattern Strength");
    strength.update_property(&[gtk::accessible::Property::Label(&strength_label)]);
    let strength_row = adw::ActionRow::builder().title(strength_label).build();
    strength_row.add_suffix(&strength);
    let inverted = adw::SwitchRow::builder()
        .title(gettext("Black Background"))
        .subtitle(gettext("Only the pattern has the colors"))
        .active(draft.is_inverted)
        .build();

    let maker = Rc::new(Maker {
        draft: RefCell::new(draft),
        colors,
        turn,
        fewer,
        more,
        pattern_rows: [strength_row.clone().upcast(), inverted.clone().upcast()],
        tiles: RefCell::default(),
        wait: Cell::new(None),
        on_change: Box::new(on_change),
    });
    list.append(&color_row);
    if !patterns.is_empty() {
        list.append(&maker.pattern_strip(patterns));
    }
    list.append(&strength_row);
    list.append(&inverted);

    let this = maker.clone();
    maker.turn.connect_clicked(move |_| {
        this.change(|draft| draft.angle = (draft.angle + TURN) % 360);
    });
    let this = maker.clone();
    maker.fewer.connect_clicked(move |_| {
        this.change(|draft| {
            draft.colors.pop();
        });
        this.show_colors();
    });
    let this = maker.clone();
    maker.more.connect_clicked(move |_| {
        this.change(|draft| draft.colors.push(COLORS[draft.colors.len() % MOST_COLORS]));
        this.show_colors();
    });
    let this = maker.clone();
    strength.connect_value_changed(move |scale| {
        this.draft.borrow_mut().strength = scale.value().round() as i32;
        this.change_soon();
    });
    let this = maker.clone();
    inverted.connect_active_notify(move |row| {
        let is_inverted = row.is_active();
        this.change(|draft| draft.is_inverted = is_inverted);
    });
    maker.show_colors();
    maker.show_pattern();
}

impl Maker {
    fn change(&self, change: impl FnOnce(&mut Draft)) {
        change(&mut self.draft.borrow_mut());
        let draft = self.draft.borrow().clone();
        (self.on_change)(&draft);
    }

    fn change_soon(self: &Rc<Self>) {
        if let Some(waiting) = self.wait.take() {
            waiting.remove();
        }
        let maker = self.clone();
        self.wait
            .set(Some(glib::timeout_add_local_once(REST, move || {
                maker.wait.set(None);
                maker.change(|_| {});
            })));
    }

    fn show_colors(self: &Rc<Self>) {
        while let Some(button) = self.colors.first_child() {
            self.colors.remove(&button);
        }
        let colors = self.draft.borrow().colors.clone();
        self.turn.set_visible(colors.len() == 2);
        self.fewer.set_sensitive(colors.len() > 1);
        self.more.set_sensitive(colors.len() < MOST_COLORS);
        for (index, color) in colors.iter().enumerate() {
            let button = color_button(*color, index);
            let maker = Rc::downgrade(self);
            button.connect_rgba_notify(move |button| {
                let color = rgb(&button.rgba());
                if let Some(maker) = maker.upgrade() {
                    maker.change(|draft| draft.colors[index] = color);
                }
            });
            self.colors.append(&button);
        }
    }

    fn pattern_strip(self: &Rc<Self>, patterns: &[Background]) -> gtk::ListBoxRow {
        let strip = gtk::Box::builder()
            .spacing(14)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        let none = gtk::Label::builder()
            .label(gettext("None"))
            .css_classes(["caption"])
            .build();
        let mut tiles = vec![(None, tile(&none, &gettext("No Pattern")))];
        for (index, pattern) in patterns.iter().enumerate() {
            let backdrop = Backdrop::small();
            backdrop.show(Some(Look {
                background: pattern.clone(),
                dimming: 0,
            }));
            let number = (index + 1).to_string();
            let label = gettext("Pattern {number}").replace("{number}", &number);
            let button = tile(backdrop.widget(), &label);
            tiles.push((Some(pattern.id), button));
        }
        for (index, (_, button)) in tiles.iter().enumerate() {
            let maker = Rc::downgrade(self);
            let pattern = index.checked_sub(1).map(|index| patterns[index].clone());
            button.connect_clicked(move |_| {
                if let Some(maker) = maker.upgrade() {
                    maker.change(|draft| {
                        if draft.pattern.is_none() {
                            draft.is_inverted = super::is_dark();
                        }
                        draft.pattern = pattern.clone();
                    });
                    maker.show_pattern();
                }
            });
            strip.append(button);
        }
        self.tiles.replace(tiles);
        let scroller = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&strip)
            .build();
        gtk::ListBoxRow::builder()
            .child(&scroller)
            .activatable(false)
            .build()
    }

    fn show_pattern(&self) {
        let current = self.draft.borrow().pattern.as_ref().map(|own| own.id);
        for (id, button) in &*self.tiles.borrow() {
            if *id == current {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
        for row in &self.pattern_rows {
            row.set_visible(current.is_some());
        }
    }
}

fn tile(content: &impl IsA<gtk::Widget>, label: &str) -> gtk::Button {
    let frame = gtk::Overlay::builder()
        .child(content)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["wallpaper-frame", "pattern"])
        .build();
    frame.set_size_request(PATTERN_TILE.0, PATTERN_TILE.1);
    let button = gtk::Button::builder()
        .child(&frame)
        .tooltip_text(label)
        .css_classes(["flat", "wallpaper-choice", "pattern"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

fn color_button(color: i32, index: usize) -> gtk::ColorDialogButton {
    let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_rgba(&rgba(color));
    button.add_css_class("custom-color");
    button.set_valign(gtk::Align::Center);
    // GTK's own swatch is wide.
    if let Some(inner) = button.first_child().and_then(|button| button.first_child()) {
        inner.set_size_request(SWATCH, SWATCH);
    }
    let label = gettext("Color {number}").replace("{number}", &(index + 1).to_string());
    button.set_tooltip_text(Some(&label));
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button
}

/// The drawings of the installed backgrounds, each once.
pub fn patterns(installed: &[Background]) -> Vec<Background> {
    let mut found: Vec<Background> = Vec::new();
    for background in installed {
        let is_pattern = matches!(background.r#type, BackgroundType::Pattern(_));
        let file = |one: &Background| one.document.as_ref().map(|drawing| drawing.document.id);
        let is_known = found.iter().any(|known| file(known) == file(background));
        if is_pattern && !is_known {
            found.push(background.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{BackgroundFill, Draft};

    #[test]
    fn the_number_of_colors_makes_the_fill() {
        let mut draft = Draft {
            colors: vec![1, 2, 3, 4],
            angle: 90,
            pattern: None,
            strength: 50,
            is_inverted: false,
        };
        assert!(
            matches!(draft.fill(), BackgroundFill::FreeformGradient(fill) if fill.colors.len() == 4)
        );
        draft.colors.truncate(2);
        let fill = draft.fill();
        assert!(matches!(&fill, BackgroundFill::Gradient(fill) if fill.rotation_angle == 90));
        let again = Draft::of(&draft.background()).expect("not a photo");
        assert_eq!((again.colors, again.angle), (vec![1, 2], 90));
        draft.colors.truncate(1);
        assert!(matches!(draft.fill(), BackgroundFill::Solid(fill) if fill.color == 1));
    }
}
