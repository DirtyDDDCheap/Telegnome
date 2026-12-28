//! A swipe of a message to the left answers it.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use crate::components::message_bubble::{CAN_REPLY_CLASS, beside, id_and_day, picking};
use crate::components::swipe::{self, Sliding, Swiped, Way};

const ENOUGH: f64 = 75.0;
/// The message lags behind the fingers more and more.
const PULL: f64 = 25.0;

struct Reply {
    area: glib::WeakRef<gtk::ScrolledWindow>,
    list: glib::WeakRef<gtk::ListView>,
    held: RefCell<Option<Held>>,
    /// On its way back.
    leaving: Rc<RefCell<Option<Held>>>,
}

struct Held {
    message_id: i64,
    row: Sliding,
    /// The part of the row that moves.
    line: gtk::Overlay,
    /// Stands just past the end of the message and moves with it.
    mark: gtk::Image,
}

pub(super) fn install(area: &gtk::ScrolledWindow, list: &gtk::ListView) {
    // A message moves out of the column on a wide window, which the list would cut off.
    // What is around the list still cuts at the edges of the chat.
    area.set_overflow(gtk::Overflow::Hidden);
    let reply = Reply {
        area: area.downgrade(),
        list: list.downgrade(),
        held: RefCell::default(),
        leaving: Rc::default(),
    };
    swipe::install(area, reply);
}

fn damped(offset: f64) -> f64 {
    let way = offset.min(0.0).abs();
    -(PULL * (way + 1.0).log2()).min(way)
}

impl Held {
    fn new(row: &gtk::Widget) -> Option<Self> {
        let (message_id, _) = id_and_day(row)?;
        let row = row.clone().downcast::<Sliding>().ok()?;
        let line = row.last_child()?.downcast::<gtk::Overlay>().ok()?;
        let mark = gtk::Image::builder()
            .icon_name("ggram-reply-symbolic")
            .css_classes(["swipe-mark", "beside"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .can_target(false)
            .opacity(0.0)
            .build();
        line.add_overlay(&mark);
        Some(Self {
            message_id,
            row,
            line,
            mark,
        })
    }

    fn drop_mark(&self) {
        if self.mark.parent().as_ref() == Some(self.line.upcast_ref()) {
            self.line.remove_overlay(&self.mark);
        }
    }
}

impl Reply {
    fn finish_last(&self) {
        if let Some(last) = self.leaving.take() {
            last.row.move_to(0.0);
            last.drop_mark();
        }
    }
}

impl Swiped for Reply {
    fn begin(&self, way: Way, x: f64, y: f64) -> bool {
        if way != Way::Left || picking::is_on() {
            return false;
        }
        let (Some(area), Some(list)) = (self.area.upgrade(), self.list.upgrade()) else {
            return false;
        };
        let area = area.upcast::<gtk::Widget>();
        if swipe::is_over_wide_content(&area, x, y) {
            return false;
        }
        let held = beside::row_at(&list, &area, x, y)
            .filter(|(row, _)| row.has_css_class(CAN_REPLY_CLASS))
            .and_then(|(row, _)| Held::new(&row));
        let Some(held) = held else {
            return false;
        };
        self.finish_last();
        list.set_overflow(gtk::Overflow::Visible);
        self.held.replace(Some(held));
        true
    }

    fn moved(&self, offset: f64) {
        if let Some(held) = &*self.held.borrow() {
            let offset = damped(offset);
            held.row.move_to(offset);
            swipe::show_mark(&held.mark, -offset / ENOUGH, -offset >= ENOUGH);
        }
    }

    fn end(&self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if -held.row.offset() >= ENOUGH {
            let id = held.message_id.to_variant();
            let _ = held.line.activate_action("msg.reply", Some(&id));
        }
        held.mark.add_css_class("leaving");
        let row = held.row.clone();
        self.leaving.replace(Some(held));
        let (leaving, list) = (Rc::downgrade(&self.leaving), self.list.clone());
        row.settle(move |offset| {
            let Some(leaving) = leaving.upgrade() else {
                return;
            };
            if offset != 0.0 {
                if let Some(held) = &*leaving.borrow() {
                    held.mark.set_opacity(-offset / ENOUGH);
                }
                return;
            }
            if let Some(held) = leaving.take() {
                held.drop_mark();
            }
            if let Some(list) = list.upgrade() {
                list.set_overflow(gtk::Overflow::Hidden);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_fingers_then_lags() {
        assert_eq!(damped(-10.0), -10.0);
        assert!(damped(-400.0) > -230.0);
        assert_eq!(damped(30.0), 0.0);
    }
}
