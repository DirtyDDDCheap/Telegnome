//! Selecting a part of a message's text with the mouse. One message at a time has a selection.
//! The text never takes the keyboard focus, so typing still goes to the composer.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::types::FormattedText;

use super::MessageRow;
use crate::components::clipboard;
use crate::modules::rich_text;

/// Part of a message's text, in characters.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub message_id: i64,
    pub start: usize,
    pub text: String,
    /// The whole text that it is a part of.
    pub source: FormattedText,
}

impl Selection {
    pub fn formatted(&self) -> FormattedText {
        rich_text::part(&self.source, self.start, &self.text)
            .map_or_else(|| rich_text::plain(&self.text), |(text, _)| text)
    }
}

struct Source {
    label: glib::WeakRef<gtk::Label>,
    shown: Rc<RefCell<Option<MessageRow>>>,
}

thread_local! {
    /// The text pressed last, the only one that can have a selection.
    static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
}

pub fn install(label: &gtk::Label, shown: Rc<RefCell<Option<MessageRow>>>) {
    label.set_selectable(true);
    label.set_focusable(false);

    let press = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let weak = label.downgrade();
    press.connect_pressed(move |_, _, _, _| {
        let previous = SOURCE.replace(Some(Source {
            label: weak.clone(),
            shown: shown.clone(),
        }));
        let previous = previous.and_then(|source| source.label.upgrade());
        if let Some(previous) = previous.filter(|label| weak.upgrade().as_ref() != Some(label)) {
            previous.select_region(0, 0);
        }
    });
    label.add_controller(press);
}

pub fn current() -> Option<Selection> {
    SOURCE.with_borrow(|source| {
        let source = source.as_ref()?;
        let label = source.label.upgrade()?;
        let (start, end) = label.selection_bounds()?;
        let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
        let text: String = label.text().chars().skip(start).take(end - start).collect();
        let shown = source.shown.borrow();
        let row = shown.as_ref().filter(|_| !text.trim().is_empty())?;
        Some(Selection {
            message_id: row.id,
            start,
            text,
            source: row.drawn_formatted(),
        })
    })
}

pub fn clear() {
    let label = SOURCE.with_borrow(|source| source.as_ref().and_then(|s| s.label.upgrade()));
    if let Some(label) = label {
        label.select_region(0, 0);
    }
}

/// Ctrl+C copies the selected part, unless the focused text has a selection of its own.
pub fn install_copy_key(page: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    keys.connect_key_pressed(|controller, key, _, state| {
        let is_copy = matches!(key, gdk::Key::c | gdk::Key::C)
            && state & gtk::accelerator_get_default_mod_mask() == gdk::ModifierType::CONTROL_MASK;
        let Some(widget) = controller.widget().filter(|_| is_copy) else {
            return glib::Propagation::Proceed;
        };
        let has_own_selection = widget
            .root()
            .and_then(|root| root.focus())
            .and_downcast::<gtk::TextView>()
            .is_some_and(|view| view.buffer().has_selection());
        match current() {
            Some(selection) if !has_own_selection => {
                clipboard::copy(&widget.clipboard(), selection.formatted());
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    page.add_controller(keys);
}
