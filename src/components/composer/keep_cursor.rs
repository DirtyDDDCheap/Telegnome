//! Keeps the cursor in view when the text box grows. GTK animates the scrolling to pasted
//! text, and until that ends it ignores the box's new height (gtktextview.c, size_allocate):
//! the text stopped short of its end, or an empty space stayed below it.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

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

        let (is_waiting, height, frame) = (is_waiting.clone(), view.height(), Cell::new(0));
        view.add_tick_callback(move |view, _| {
            frame.set(frame.get() + 1);
            match frame.get() {
                // The box has its new height only after this frame.
                1 => return glib::ControlFlow::Continue,
                2 if added > 1 || view.height() != height => {
                    if let Some(adjustment) = view.vadjustment() {
                        // Ends the animation.
                        adjustment.set_value(adjustment.value());
                    }
                    view.queue_allocate();
                    return glib::ControlFlow::Continue;
                }
                2 => {}
                _ => view.scroll_mark_onscreen(&view.buffer().get_insert()),
            }
            is_waiting.set(false);
            glib::ControlFlow::Break
        });
    });
}
