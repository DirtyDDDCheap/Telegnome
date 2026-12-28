//! The long quotes of a message open and close at a click, and the row grows or shrinks along.

use relm4::adw;
use relm4::gtk;
use relm4::gtk::prelude::*;

use super::TEXT_ACTION;
use crate::components::swipe::Sliding;
use crate::components::text_blocks;

/// `end` is where the quote ends in the row.
pub(super) fn toggle(
    row: &Sliding,
    label: &gtk::Label,
    message_id: i64,
    end: impl Fn(&gtk::Widget) -> Option<f32> + 'static,
) {
    row.finish_fold();
    let weak = label.downgrade();
    let draw = move || {
        if let Some(label) = weak.upgrade() {
            let _ = label.activate_action(TEXT_ACTION, None);
        }
    };
    let height = || row.measure(gtk::Orientation::Vertical, row.width()).1;
    let before = height();
    let is_open = text_blocks::toggle(message_id);
    draw();
    let change = (height() - before).abs();
    if change == 0 || !adw::is_animations_enabled(row) {
        return;
    }

    if is_open {
        row.fold((change, 0), Box::new(end), || ());
    } else {
        text_blocks::draw_open(message_id, &draw);
        row.fold((0, change), Box::new(end), draw);
    }
}
