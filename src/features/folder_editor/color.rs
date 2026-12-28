//! The color of a folder's tag, which only Premium users choose.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use crate::components::name_colors;
use crate::components::widgets::choice_buttons;
use crate::libs::tdlib::option_bool;

const NONE: i32 = -1;

/// `on_pick` gets -1 for no color.
pub(super) fn group(color: i32, on_pick: impl Fn(i32) + Clone + 'static) -> adw::PreferencesGroup {
    let ids: Vec<i32> = (NONE..name_colors::BASE_COUNT).collect();
    let buttons: Vec<gtk::Button> = ids.iter().map(|id| swatch(*id)).collect();
    let line = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    for button in &buttons {
        line.append(button);
    }
    let selected = ids.iter().position(|id| *id == color.max(NONE));
    choice_buttons(&buttons, selected, move |index| on_pick(ids[index]));

    let row = adw::PreferencesRow::builder()
        .activatable(false)
        .focusable(false)
        .title(gettext("Folder Color"))
        .child(&line)
        .build();
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Folder Color"))
        .description(gettext(
            "This color will be used for the folder's tag in the chat list. Telegram Premium only.",
        ))
        .build();
    group.add(&row);
    line.set_sensitive(false);
    relm4::spawn_local(async move {
        line.set_sensitive(option_bool("is_premium").await == Some(true));
    });
    group
}

fn swatch(id: i32) -> gtk::Button {
    let button = gtk::Button::builder().valign(gtk::Align::Center).build();
    let label = if id == NONE {
        button.set_icon_name("ggram-close-symbolic");
        button.set_css_classes(&["accent-swatch"]);
        gettext("No color")
    } else {
        let [named, color] = name_colors::classes(id);
        button.set_css_classes(&["accent-swatch", "folder-swatch", &named, &color]);
        gettext("Color {number}").replace("{number}", &(id + 1).to_string())
    };
    button.set_tooltip_text((id == NONE).then_some(&label));
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button
}
