//! Clicks beside a message, also outside the column of messages: a double click replies to
//! it, a right click opens its menu.

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, graphene};

/// The actions of a message's row. The menu's takes the click's place in the row.
pub const REPLY: &str = "row.reply";
pub const MENU: &str = "row.menu";

pub fn install(area: &gtk::ScrolledWindow, list: &gtk::ListView) {
    let double_click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let weak = list.downgrade();
    double_click.connect_pressed(move |gesture, presses, x, y| {
        let (Some(area), Some(list)) = (gesture.widget(), weak.upgrade()) else {
            return;
        };
        if presses == 2
            && !is_on(&area, x, y, is_part_of_message)
            && let Some((row, _)) = row_at(&list, &area, x, y)
        {
            let _ = row.activate_action(REPLY, None);
        }
    });
    area.add_controller(double_click);

    let right_click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let weak = list.downgrade();
    right_click.connect_pressed(move |gesture, _, x, y| {
        let (Some(area), Some(list)) = (gesture.widget(), weak.upgrade()) else {
            return;
        };
        // The bubble opens its menu itself.
        if !is_on(&area, x, y, is_bubble)
            && let Some((row, place)) = row_at(&list, &area, x, y)
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let place = (f64::from(place.x()), f64::from(place.y()));
            let _ = row.activate_action(MENU, Some(&place.to_variant()));
        }
    });
    area.add_controller(right_click);
}

fn is_bubble(widget: &gtk::Widget) -> bool {
    widget.has_css_class("bubble") || widget.is::<gtk::Scrollbar>()
}

fn is_part_of_message(widget: &gtk::Widget) -> bool {
    // A listed message is as wide as the page: only what it shows counts.
    let is_listed = widget.has_css_class("listed");
    (is_bubble(widget) && !is_listed)
        || widget.has_css_class("reply-quote")
        || widget.is::<gtk::Picture>()
        || widget.is::<gtk::DrawingArea>()
        || widget.is::<gtk::Label>()
        || widget.is::<gtk::Button>()
        || widget.is::<relm4::adw::Avatar>()
}

fn is_on(area: &gtk::Widget, x: f64, y: f64, test: fn(&gtk::Widget) -> bool) -> bool {
    let picked = area.pick(x, y, gtk::PickFlags::DEFAULT);
    std::iter::successors(picked, |widget| widget.parent())
        .take_while(|widget| widget != area)
        .any(|widget| test(&widget))
}

/// The row at this height, and the point's place in it.
fn row_at(
    list: &gtk::ListView,
    area: &gtk::Widget,
    x: f64,
    y: f64,
) -> Option<(gtk::Widget, graphene::Point)> {
    let point = graphene::Point::new(x as f32, y as f32);
    std::iter::successors(list.first_child(), |item| item.next_sibling())
        .filter(|item| item.is_mapped())
        .find_map(|item| {
            let row = item.first_child()?;
            let place = area.compute_point(&row, &point)?;
            (0.0..row.height() as f32)
                .contains(&place.y())
                .then_some((row, place))
        })
}
