//! Keeps the cursor in view when the text box grows. GTK animates the scrolling to pasted
//! text, and until that ends it ignores the box's new height (gtktextview.c, size_allocate):
//! the text stopped short of its end, or an empty space stayed below it.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

/// A window with a caption grows some frames after its text did.
const SETTLED: u32 = 20;

pub fn install(view: &gtk::TextView) {
    let is_waiting: Rc<Cell<bool>> = Rc::default();
    let length = Cell::new(0);
    let weak = view.downgrade();
    view.buffer().connect_changed(move |buffer| {
        let added = (buffer.char_count() - length.replace(buffer.char_count())).abs();
        let Some(view) = weak.upgrade() else {
            return;
        };
        if is_waiting.replace(true) {
            return;
        }

        let (is_waiting, frame) = (is_waiting.clone(), Cell::new(0));
        let height = Cell::new(view.height());
        view.add_tick_callback(move |view, _| {
            frame.set(frame.get() + 1);
            // The box has its new height only after the first frame.
            let has_grown = frame.get() > 1 && height.replace(view.height()) != view.height();
            match frame.get() {
                1 => {}
                2 if added > 1 || has_grown => take_new_height(view),
                3 => {
                    is_waiting.set(false);
                    view.scroll_mark_onscreen(&view.buffer().get_insert());
                }
                SETTLED.. => return glib::ControlFlow::Break,
                _ if has_grown => take_new_height(view),
                _ => {}
            }
            glib::ControlFlow::Continue
        });
    });
}

fn take_new_height(view: &gtk::TextView) {
    if let Some(adjustment) = view.vadjustment() {
        // Ends the animation.
        adjustment.set_value(adjustment.value());
    }
    view.queue_allocate();
}
