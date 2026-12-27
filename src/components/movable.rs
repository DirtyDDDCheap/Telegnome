//! Rows of a list that change places by dragging, or with Alt and the arrows.

use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, glib};

/// Where a row goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// To the place of the row with this id.
    PlaceOf(i64),
    /// By this many rows, with the keyboard.
    Step(isize),
}

/// `ids` in their new order, or `None` if nothing moves.
pub fn moved(ids: &[i64], id: i64, to: To) -> Option<Vec<i64>> {
    let place = |id| ids.iter().position(|other| *other == id);
    let from = place(id)?;
    let to = match to {
        To::PlaceOf(other) => place(other)?,
        To::Step(step) => from.checked_add_signed(step)?.min(ids.len() - 1),
    };
    let mut moved = ids.to_vec();
    let id = moved.remove(from);
    moved.insert(to, id);
    (from != to).then_some(moved)
}

/// `on_move` gets the id of the row that moves.
pub fn install(row: &adw::ActionRow, id: i64, on_move: impl Fn(i64, To) + 'static) {
    let on_move = Rc::new(on_move);
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .content(&gdk::ContentProvider::for_value(&id.to_value()))
        .build();
    let dragged = row.downgrade();
    drag.connect_drag_begin(move |drag, _| {
        if let Some(row) = dragged.upgrade() {
            drag.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
        }
    });
    row.add_controller(drag);

    let drop = gtk::DropTarget::new(glib::Type::I64, gdk::DragAction::MOVE);
    let dropped = on_move.clone();
    drop.connect_drop(move |_, value, _, _| {
        let Ok(dragged) = value.get::<i64>() else {
            return false;
        };
        dropped(dragged, To::PlaceOf(id));
        true
    });
    row.add_controller(drop);

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let step = match key {
            gdk::Key::Up => -1,
            gdk::Key::Down => 1,
            _ => return glib::Propagation::Proceed,
        };
        if !modifiers.contains(gdk::ModifierType::ALT_MASK) {
            return glib::Propagation::Proceed;
        }
        on_move(id, To::Step(step));
        glib::Propagation::Stop
    });
    row.add_controller(keys);
}

pub fn handle() -> gtk::Image {
    let handle = gtk::Image::from_icon_name("ggram-drag-symbolic");
    handle.add_css_class("dim-label");
    handle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_takes_the_place_of_another() {
        assert_eq!(moved(&[1, 2, 3], 1, To::PlaceOf(3)), Some(vec![2, 3, 1]));
        assert_eq!(moved(&[1, 2, 3], 3, To::PlaceOf(1)), Some(vec![3, 1, 2]));
        assert_eq!(moved(&[1, 2, 3], 2, To::PlaceOf(2)), None);
        assert_eq!(moved(&[1, 2, 3], 9, To::PlaceOf(2)), None);
    }

    #[test]
    fn a_step_ends_at_the_edges() {
        assert_eq!(moved(&[1, 2, 3], 2, To::Step(-1)), Some(vec![2, 1, 3]));
        assert_eq!(moved(&[1, 2, 3], 1, To::Step(-1)), None);
        assert_eq!(moved(&[1, 2, 3], 3, To::Step(1)), None);
    }
}
