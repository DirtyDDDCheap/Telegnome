//! The caption in the attachment preview: formatted text of several lines, like the composer's.

use gettextrs::gettext;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

use super::rich_text::RichText;
use super::{format, keep_cursor, paste};

const MAX_HEIGHT: i32 = 140;

pub struct Caption {
    pub row: adw::PreferencesRow,
    pub view: gtk::TextView,
    pub text: RichText,
}

impl Caption {
    /// Enter runs `on_enter`, Shift+Enter is a new line.
    pub fn new(on_enter: impl Fn() + 'static) -> Self {
        let text = RichText::new();
        let view = gtk::TextView::builder()
            .buffer(&text.buffer)
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(14)
            .bottom_margin(14)
            .left_margin(12)
            .right_margin(12)
            .build();
        view.update_property(&[gtk::accessible::Property::Label(&gettext("Caption"))]);
        format::install(&view, &text);
        paste::install_formatted(&view, &text);
        keep_cursor::install(&view);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, state| {
            let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            if !is_enter || state.contains(gdk::ModifierType::SHIFT_MASK) {
                return glib::Propagation::Proceed;
            }
            on_enter();
            glib::Propagation::Stop
        });
        view.add_controller(keys);

        let placeholder = gtk::Label::builder()
            .label(gettext("Caption"))
            .css_classes(["dim-label"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(12)
            .margin_top(14)
            .can_target(false)
            .build();
        let hint = placeholder.clone();
        text.buffer
            .connect_changed(move |buffer| hint.set_visible(buffer.char_count() == 0));

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .max_content_height(MAX_HEIGHT)
            .child(&view)
            .build();
        let weak = scroller.downgrade();
        // A list gives its rows only their minimum height. Idle: after the text is laid out.
        let fit = move || {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(scroller) = weak.upgrade()
                    && let Some(view) = scroller.child()
                {
                    let width = if view.width() > 0 { view.width() } else { -1 };
                    let (_, height, _, _) = view.measure(gtk::Orientation::Vertical, width);
                    scroller.set_min_content_height(height.min(MAX_HEIGHT));
                }
            });
        };
        fit();
        text.buffer.connect_changed(move |_| fit());
        // One line is lower than the row, by how much depends on the font.
        let overlay = gtk::Overlay::builder()
            .child(&scroller)
            .valign(gtk::Align::Center)
            .build();
        overlay.add_overlay(&placeholder);
        let row = adw::PreferencesRow::builder()
            .css_classes(["caption-row"])
            .activatable(false)
            .focusable(false)
            .child(&overlay)
            .build();
        Self { row, view, text }
    }

    /// Typing anywhere in the dialog goes to the caption.
    pub fn take_typing_of(&self, dialog: &adw::Dialog) {
        let keys = gtk::EventControllerKey::builder()
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let view = self.view.downgrade();
        keys.connect_key_pressed(move |controller, key, _, state| {
            let is_shortcut =
                state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
            // Space and Enter press the focused button.
            let is_text = key
                .to_unicode()
                .is_some_and(|c| !c.is_control() && !c.is_whitespace());
            match view.upgrade() {
                Some(view) if is_text && !is_shortcut && !view.has_focus() => {
                    view.grab_focus();
                    controller.forward(&view).into()
                }
                _ => glib::Propagation::Proceed,
            }
        });
        dialog.add_controller(keys);
    }
}
