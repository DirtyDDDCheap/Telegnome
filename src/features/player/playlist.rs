//! The songs of the chat in the order they play, and how they repeat.

use gettextrs::gettext;
use relm4::gtk::{self, glib, prelude::*};

use super::queue::Order;
use super::{Repeat, Status, Track};
use crate::components::cover::Cover;
use crate::components::sound_controls::popover_button;
use crate::components::widgets::icon_button;
use crate::libs::format::format_duration;

const WIDTH: i32 = 320;
const MAX_HEIGHT: i32 = 360;
const COVER: i32 = 36;

pub fn button() -> gtk::MenuButton {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["player-list"])
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(MAX_HEIGHT)
        .width_request(WIDTH)
        .build();

    let order = icon_button("ggram-order-symbolic", "");
    order.connect_clicked(|_| {
        super::set_order(match super::order() {
            Order::Normal => Order::Reversed,
            Order::Reversed => Order::Shuffled,
            Order::Shuffled => Order::Normal,
        });
    });
    let repeat = icon_button("ggram-repeat-symbolic", "");
    repeat.connect_clicked(|_| {
        super::set_repeat(match super::repeat() {
            Repeat::Never => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Never,
        });
    });
    let heading = gtk::Label::builder()
        .label(gettext("Music in This Chat"))
        .xalign(0.0)
        .hexpand(true)
        .css_classes(["heading"])
        .build();
    let header = gtk::Box::builder()
        .css_classes(["player-list-header"])
        .build();
    header.append(&heading);
    header.append(&order);
    header.append(&repeat);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content.append(&header);
    content.append(&scroller);
    let button = popover_button(&content, &gettext("Playlist"));
    button.set_icon_name("ggram-playlist-symbolic");
    let Some(popover) = button.popover() else {
        return button;
    };
    popover.add_css_class("player-popover");

    list.connect_row_activated(|_, row| {
        let id = row.widget_name().parse().ok();
        let current = super::track().and_then(|track| track.message_id());
        if current.is_some() && current == id {
            super::toggle();
        } else if let Some(id) = id {
            super::play_queued(id);
        }
    });

    let refresh = {
        let list = list.clone();
        move || {
            refresh_order(&order);
            refresh_repeat(&repeat);
            fill(&list);
        }
    };
    popover.connect_show({
        let refresh = refresh.clone();
        move |_| {
            refresh();
            // After the layout: a new row has no place yet.
            let (list, scroller) = (list.clone(), scroller.clone());
            glib::idle_add_local_once(move || show_current(&list, &scroller));
        }
    });
    super::observe(&popover.clone(), move |change| {
        if change == super::Change::State && popover.is_visible() {
            refresh();
        }
    });
    button
}

fn refresh_order(button: &gtk::Button) {
    let (icon, name) = match super::order() {
        Order::Normal => ("ggram-order-symbolic", gettext("Oldest First")),
        Order::Reversed => ("ggram-order-reversed-symbolic", gettext("Newest First")),
        Order::Shuffled => ("ggram-shuffle-symbolic", gettext("Shuffle")),
    };
    set_mode(button, icon, &name, super::order() != Order::Normal);
}

fn refresh_repeat(button: &gtk::Button) {
    let (icon, name) = match super::repeat() {
        Repeat::Never => ("ggram-repeat-symbolic", gettext("Don’t Repeat")),
        Repeat::All => ("ggram-repeat-symbolic", gettext("Repeat All")),
        Repeat::One => ("ggram-repeat-one-symbolic", gettext("Repeat One")),
    };
    set_mode(button, icon, &name, super::repeat() != Repeat::Never);
}

fn set_mode(button: &gtk::Button, icon: &str, name: &str, is_on: bool) {
    button.set_icon_name(icon);
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    if is_on {
        button.add_css_class("accent");
    } else {
        button.remove_css_class("accent");
    }
}

/// Rows that stay keep their widgets, so the focus and the place in the list do too.
fn fill(list: &gtk::ListBox) {
    let mut tracks = super::queued();
    if super::order() == Order::Reversed {
        tracks.reverse();
    }
    let ids: Vec<String> = tracks
        .iter()
        .map(|track| track.message_id().unwrap_or_default().to_string())
        .collect();
    let shown: Vec<String> = rows(list)
        .map(|row| row.widget_name().to_string())
        .collect();
    if ids != shown {
        list.remove_all();
        for (track, id) in tracks.iter().zip(&ids) {
            list.append(&row(track, id));
        }
    }

    let current = super::track().and_then(|track| track.message_id());
    let icon = if super::status() == Status::Playing {
        "ggram-pause-symbolic"
    } else {
        "ggram-play-symbolic"
    };
    for row in rows(list) {
        let is_current = current.is_some_and(|id| row.widget_name().as_str() == id.to_string());
        if is_current {
            row.add_css_class("accent");
        } else {
            row.remove_css_class("accent");
        }
        let image = row
            .child()
            .and_then(|content| content.first_child())
            .and_then(|cover| cover.last_child())
            .and_downcast::<gtk::Image>();
        if let Some(image) = image {
            image.set_icon_name(Some(if is_current {
                icon
            } else {
                "ggram-play-symbolic"
            }));
        }
    }
}

fn rows(list: &gtk::ListBox) -> impl Iterator<Item = gtk::ListBoxRow> {
    let list = list.clone();
    (0..).map_while(move |index| list.row_at_index(index))
}

fn row(track: &Track, id: &str) -> gtk::ListBoxRow {
    let label = |text: &str, class: &str| {
        gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes([class])
            .visible(!text.is_empty())
            .build()
    };
    let names = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    names.append(&label(&track.title, "player-title"));
    names.append(&label(&track.artist, "player-artist"));

    let content = gtk::Box::builder().spacing(12).build();
    let cover = Cover::new(COVER);
    let song = track.is_music.then_some(&track.file);
    cover.show_song(track.cover.as_ref(), song, || ());
    cover.set_icon(Some("ggram-play-symbolic"));
    content.append(&cover.root);
    content.append(&names);
    content.append(&label(&format_duration(track.seconds), "player-artist"));
    let row = gtk::ListBoxRow::builder().child(&content).build();
    row.set_widget_name(id);
    row
}

fn show_current(list: &gtk::ListBox, scroller: &gtk::ScrolledWindow) {
    let current = rows(list).find(|row| row.has_css_class("accent"));
    let bounds = current.and_then(|row| row.compute_bounds(list));
    if let Some(bounds) = bounds {
        let adjustment = scroller.vadjustment();
        let middle = f64::from(bounds.y() + bounds.height() / 2.0);
        adjustment.set_value(middle - adjustment.page_size() / 2.0);
    }
}
