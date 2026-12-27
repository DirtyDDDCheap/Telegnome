//! A swipe of a message to the left answers it.

use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;

use crate::components::message_bubble::{CAN_REPLY_CLASS, beside};
use crate::components::swipe::{self, Slide, Swiped, Way};

const ENOUGH: f64 = 75.0;
/// The message lags behind the fingers more and more.
const PULL: f64 = 25.0;
const MARK_SIZE: i32 = 36;

struct Reply {
    area: gtk::glib::WeakRef<gtk::ScrolledWindow>,
    list: gtk::glib::WeakRef<gtk::ListView>,
    slide: Rc<Slide>,
    mark: gtk::Image,
}

pub(super) fn install(area: &gtk::ScrolledWindow, list: &gtk::ListView, stage: &gtk::Overlay) {
    let mark = gtk::Image::builder()
        .icon_name("ggram-reply-symbolic")
        .css_classes(["swipe-mark"])
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_end(16)
        .can_target(false)
        .visible(false)
        .build();
    let slide = Rc::new(Slide::new(&[]));
    stage.add_overlay(&slide.root);
    stage.add_overlay(&mark);
    let reply = Reply {
        area: area.downgrade(),
        list: list.downgrade(),
        slide,
        mark,
    };
    swipe::install(area, reply);
}

fn damped(offset: f64) -> f64 {
    let way = offset.min(0.0).abs();
    -(PULL * (way + 1.0).log2()).min(way)
}

impl Swiped for Reply {
    fn begin(&self, way: Way, x: f64, y: f64) -> bool {
        if way != Way::Left {
            return false;
        }
        let (Some(area), Some(list)) = (self.area.upgrade(), self.list.upgrade()) else {
            return false;
        };
        let area = area.upcast::<gtk::Widget>();
        if swipe::is_over_wide_content(&area, x, y) {
            return false;
        }
        let Some((row, _)) = beside::row_at(&list, &area, x, y) else {
            return false;
        };
        let stage = self.slide.root.parent();
        let Some(place) = stage
            .filter(|_| row.has_css_class(CAN_REPLY_CLASS))
            .and_then(|stage| self.slide.lift(&row, &stage, false))
        else {
            return false;
        };
        let middle = (place.y() + place.height() / 2.0) as i32;
        let end = (area.height() - MARK_SIZE).max(0);
        self.mark
            .set_margin_top((middle - MARK_SIZE / 2).clamp(0, end));
        true
    }

    fn moved(&self, offset: f64) {
        let offset = damped(offset);
        self.slide.move_to(offset);
        swipe::show_mark(&self.mark, -offset / ENOUGH, -offset >= ENOUGH);
    }

    fn end(&self) {
        self.mark.set_visible(false);
        if -self.slide.offset() >= ENOUGH
            && let Some(row) = self.slide.row()
        {
            let _ = row.activate_action(beside::REPLY, None);
        }
        let slide = Rc::downgrade(&self.slide);
        self.slide.settle(0.0, move || {
            if let Some(slide) = slide.upgrade() {
                slide.drop_row();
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
