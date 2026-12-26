//! A double click beside a message replies to it, also outside the column of messages.

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

/// The action of the message's row.
pub const ACTION: &str = "row.reply";

pub fn install(area: &gtk::ScrolledWindow, list: &gtk::ListView) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let list = list.downgrade();
    click.connect_pressed(move |gesture, presses, x, y| {
        let (Some(area), Some(list)) = (gesture.widget(), list.upgrade()) else {
            return;
        };
        let is_beside = area
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|widget| !is_part_of_message(&widget, &area));
        if presses != 2 || !is_beside {
            return;
        }
        if let Some(row) = row_at(&list, &area, y as f32) {
            let _ = row.activate_action(ACTION, None);
        }
    });
    area.add_controller(click);
}

fn is_part_of_message(widget: &gtk::Widget, area: &gtk::Widget) -> bool {
    std::iter::successors(Some(widget.clone()), |widget| widget.parent())
        .take_while(|widget| widget != area)
        .any(|widget| {
            widget.has_css_class("bubble")
                || widget.is::<gtk::Label>()
                || widget.is::<gtk::Button>()
                || widget.is::<gtk::Scrollbar>()
                || widget.is::<relm4::adw::Avatar>()
        })
}

fn row_at(list: &gtk::ListView, area: &gtk::Widget, y: f32) -> Option<gtk::Widget> {
    std::iter::successors(list.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped())
        .find(|item| {
            item.compute_bounds(area)
                .is_some_and(|bounds| bounds.y() <= y && y < bounds.y() + bounds.height())
        })?
        .first_child()
}
