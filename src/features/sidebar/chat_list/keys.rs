//! What the keyboard does in a list of chats: the row it is on while no chat is open, the
//! neighbours of the open one, and rows by their number.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::typed_view::list::TypedListView;

use super::row::ChatRow;
use crate::features::sidebar::{RowKey, SelectDirection, archive};

/// The highlight shows on the focused row while the list has this class.
const HIGHLIGHT_CLASS: &str = "highlighting";

type Rows = TypedListView<ChatRow, gtk::SingleSelection>;

#[derive(Default)]
pub(in crate::features::sidebar) struct Highlight {
    id: Cell<Option<i64>>,
}

impl Highlight {
    pub(in crate::features::sidebar) fn press(&self, rows: &Rows, key: RowKey) {
        match key {
            RowKey::Highlight(direction) => self.step(rows, direction),
            RowKey::OpenHighlighted => {
                let is_seen = rows.view.has_css_class(HIGHLIGHT_CLASS);
                if let Some(position) = self.position(rows).filter(|_| is_seen) {
                    self.clear(rows);
                    rows.selection_model.set_selected(position);
                }
            }
            RowKey::Unhighlight => self.clear(rows),
            RowKey::OpenNeighbour(direction) => {
                self.clear(rows);
                open_neighbour(rows, direction);
            }
            RowKey::OpenAt(number) => {
                let position = first_chat(rows) + number;
                if position < rows.selection_model.n_items() {
                    self.clear(rows);
                    rows.selection_model.set_selected(position);
                }
            }
        }
    }

    /// A row that changed is a new one, without the focus.
    pub(in crate::features::sidebar) fn keep(&self, rows: &Rows, id: i64) {
        if self.id.get() == Some(id)
            && let Some(position) = self.position(rows)
        {
            show(rows, position);
        }
    }

    pub(in crate::features::sidebar) fn clear(&self, rows: &Rows) {
        self.id.set(None);
        rows.view.remove_css_class(HIGHLIGHT_CLASS);
    }

    fn step(&self, rows: &Rows, direction: SelectDirection) {
        // The keys belong to the open chat.
        if rows.selection_model.selected() != gtk::INVALID_LIST_POSITION {
            return;
        }
        let next = match (direction, self.position(rows)) {
            (SelectDirection::Next, None) => Some(0),
            (SelectDirection::Next, Some(position)) => Some(position + 1),
            (SelectDirection::Previous, None) => None,
            (SelectDirection::Previous, Some(position)) => position.checked_sub(1),
        };
        let row = next.and_then(|next| Some((next, rows.get_visible(next)?)));
        if let Some((position, row)) = row {
            self.id.set(Some(row.borrow().id));
            show(rows, position);
        }
    }

    fn position(&self, rows: &Rows) -> Option<u32> {
        let id = self.id.get()?;
        (0..rows.selection_model.n_items()).find(|&position| {
            rows.get_visible(position)
                .is_some_and(|row| row.borrow().id == id)
        })
    }
}

fn show(rows: &Rows, position: u32) {
    rows.view.add_css_class(HIGHLIGHT_CLASS);
    rows.view
        .scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
    // Without the focus the list only remembers the row.
    rows.view.grab_focus();
}

/// The archive's row is above the chats.
fn first_chat(rows: &Rows) -> u32 {
    let first = rows.get_visible(0);
    u32::from(first.is_some_and(|row| row.borrow().id == archive::ROW_ID))
}

/// Around the ends too. The focus stays where it is, in the message box as a rule.
fn open_neighbour(rows: &Rows, direction: SelectDirection) {
    let first = first_chat(rows);
    let count = rows.selection_model.n_items() - first;
    if count == 0 {
        return;
    }
    let selected = rows.selection_model.selected();
    let is_none = selected == gtk::INVALID_LIST_POSITION;
    let selected = selected.saturating_sub(first);
    let position = match (direction, is_none) {
        (SelectDirection::Next, true) => 0,
        (SelectDirection::Previous, true) => count - 1,
        (SelectDirection::Next, false) => (selected + 1) % count,
        (SelectDirection::Previous, false) => (selected + count - 1) % count,
    };
    rows.selection_model.set_selected(first + position);
    rows.view
        .scroll_to(first + position, gtk::ListScrollFlags::NONE, None);
}
