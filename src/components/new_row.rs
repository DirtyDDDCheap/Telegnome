//! What keeps the styles of long lists cheap: widgets that share no rules with a theme, and
//! rows that enter without a new style for all the others.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;

/// Call from `bind`, which GTK runs right before it puts a new row into the list. In
/// `gtk_css_node_propagate_pending_changes` a new row hands "everything changed" on to every
/// row below it and all their widgets, but not while it is hidden, and it has nothing to hand
/// on once it has its style.
pub fn enter_quietly(content: &impl IsA<gtk::Widget>) {
    let Some(row) = content.parent().filter(|row| row.parent().is_none()) else {
        return;
    };
    row.set_visible(false);
    // Nobody owns the row yet: without this reference it would be gone when `bind` returns.
    let held = Rc::new(RefCell::new(None));
    let kept = held.clone();
    let handler = row.connect_parent_notify(move |row| {
        if row.parent().is_none() {
            return;
        }
        // Asking for a color computes the style.
        row.color();
        row.set_visible(true);
        if let Some((row, handler)) = kept.take() {
            gtk::Widget::disconnect(&row, handler);
        }
    });
    held.replace(Some((row, handler)));
}

pub const PART: &str = "part";

/// A box for the rows of long lists. Libadwaita has rules like `box.start + box`, and GTK
/// ignores which header they are for when it needs a style before the frame's own pass (while
/// it measures, say): every plain box then gets a new style whenever a neighbor of its row
/// changes. A name of its own keeps such rules away.
pub fn part() -> gtk::builders::BoxBuilder {
    gtk::Box::builder().css_name(PART)
}
