//! A row with a text of several lines, such as the description of a group.

use relm4::adw::prelude::*;
use relm4::{adw, gtk};

#[derive(Clone)]
pub struct TextAreaRow {
    pub row: adw::PreferencesRow,
    view: gtk::TextView,
}

impl TextAreaRow {
    /// `title` stands in the row while it is empty.
    pub fn new(title: &str, max_length: i32) -> Self {
        let view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(12)
            .right_margin(12)
            .css_classes(["description-text"])
            .build();
        view.update_property(&[gtk::accessible::Property::Label(title)]);
        let hint = gtk::Label::builder()
            .label(title)
            .css_classes(["dim-label"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(12)
            .margin_top(12)
            .margin_bottom(12)
            .can_target(false)
            .build();
        let overlay = gtk::Overlay::builder().child(&view).build();
        overlay.add_overlay(&hint);
        // An empty text view has no height until it is drawn for the first time.
        overlay.set_measure_overlay(&hint, true);
        view.buffer().connect_changed(move |buffer| {
            hint.set_visible(buffer.char_count() == 0);
            let mut end = buffer.end_iter();
            if buffer.char_count() > max_length {
                buffer.delete(&mut buffer.iter_at_offset(max_length), &mut end);
            }
        });
        Self {
            row: adw::PreferencesRow::builder()
                .activatable(false)
                .focusable(false)
                .child(&overlay)
                .build(),
            view,
        }
    }

    pub fn text(&self) -> String {
        let buffer = self.view.buffer();
        let (start, end) = buffer.bounds();
        buffer.text(&start, &end, false).trim().to_owned()
    }

    pub fn set_text(&self, text: &str) {
        self.view.buffer().set_text(text);
    }

    pub fn grab_focus(&self) {
        self.view.grab_focus();
    }

    pub fn set_sensitive(&self, is_sensitive: bool) {
        self.view.set_sensitive(is_sensitive);
    }

    pub fn connect_changed(&self, on_change: impl Fn() + 'static) {
        self.view.buffer().connect_changed(move |_| on_change());
    }
}
