//! How much a video is compressed: a slider, and the size to expect.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk::{self, prelude::*};

use crate::libs::format::format_file_size;
use crate::libs::video_edit::Quality;

/// `None` keeps the picture as it is. With the size in bytes.
pub type Choice = (Option<Quality>, i64);

pub struct QualityLine {
    pub root: gtk::Box,
    scale: gtk::Scale,
    size: gtk::Label,
    choices: RefCell<Vec<Choice>>,
    is_exact: Cell<bool>,
    /// Kept while other parts of the video, with other choices, are looked at.
    picked: Cell<Option<Quality>>,
}

impl QualityLine {
    pub fn new(picked: Option<Quality>) -> Rc<Self> {
        let name = gettext("Quality");
        let title = gtk::Label::new(Some(&name));
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        scale.set_round_digits(0);
        scale.set_hexpand(true);
        scale.update_property(&[gtk::accessible::Property::Label(&name)]);
        // Of one width, or the slider would move away under the pointer.
        let size = gtk::Label::builder()
            .css_classes(["dim-label", "numeric"])
            .width_chars(19)
            .xalign(1.0)
            .build();
        let root = gtk::Box::builder()
            .spacing(6)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.append(&title);
        root.append(&scale);
        root.append(&size);

        let line = Rc::new(Self {
            root,
            scale,
            size,
            choices: RefCell::default(),
            is_exact: Cell::default(),
            picked: Cell::new(picked),
        });
        let weak = Rc::downgrade(&line);
        line.scale.connect_change_value(move |_, _, value| {
            if let Some(line) = weak.upgrade() {
                line.pick(value.round().max(0.0) as usize);
            }
            gtk::glib::Propagation::Proceed
        });
        line
    }

    /// The best one last; `is_exact` when its size is known.
    pub fn show(&self, choices: Vec<Choice>, is_exact: bool) {
        self.is_exact.set(is_exact);
        if choices.is_empty() || *self.choices.borrow() == choices {
            return;
        }
        let last = choices.len() - 1;
        let index = closest(&choices, self.picked.get());
        let has_other_count = self.choices.replace(choices).len() != last + 1;
        if has_other_count {
            self.scale.set_sensitive(last > 0);
            self.scale.set_range(0.0, last.max(1) as f64);
            self.scale.clear_marks();
            for mark in 0..=last.max(1) {
                self.scale
                    .add_mark(mark as f64, gtk::PositionType::Bottom, None);
            }
        }
        self.scale
            .set_value(index.max(usize::from(last == 0)) as f64);
        self.describe(index);
    }

    pub fn chosen(&self) -> Option<Quality> {
        let choices = self.choices.borrow();
        choices.get(closest(&choices, self.picked.get()))?.0
    }

    pub fn reset(&self) {
        self.picked.set(None);
        let last = self.choices.borrow().len().saturating_sub(1);
        self.scale.set_value(last.max(1) as f64);
        self.describe(last);
    }

    fn pick(&self, index: usize) {
        let choice = self.choices.borrow().get(index).copied();
        if let Some((quality, _)) = choice {
            self.picked.set(quality);
            self.describe(index);
        }
    }

    fn describe(&self, index: usize) {
        let Some((quality, bytes)) = self.choices.borrow().get(index).copied() else {
            return;
        };
        let name = quality.map_or_else(|| gettext("Original"), |it| format!("{}p", it.lines));
        let about = if quality.is_none() && self.is_exact.get() {
            ""
        } else {
            "~"
        };
        let text = format!("{name} · {about}{}", format_file_size(bytes));
        self.size.set_label(&text);
        self.scale
            .update_property(&[gtk::accessible::Property::ValueText(&text)]);
    }
}

/// The best one that is no better than the picked one.
fn closest(choices: &[Choice], picked: Option<Quality>) -> usize {
    let last = choices.len().saturating_sub(1);
    let Some(picked) = picked else {
        return last;
    };
    choices
        .iter()
        .rposition(|(quality, _)| quality.is_some_and(|it| it.lines <= picked.lines))
        .unwrap_or(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libs::video_edit::QUALITIES;

    #[test]
    fn a_missing_quality_falls_back_to_a_lower_one() {
        let choices = [(Some(QUALITIES[0]), 1), (Some(QUALITIES[1]), 2), (None, 3)];
        assert_eq!(closest(&choices, Some(QUALITIES[4])), 1);
        assert_eq!(closest(&choices, Some(QUALITIES[0])), 0);
        assert_eq!(closest(&choices, None), 2);
        assert_eq!(closest(&choices[2..], Some(QUALITIES[4])), 0);
    }
}
