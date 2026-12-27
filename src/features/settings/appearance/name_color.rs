//! The color of the user's name in groups, which only Premium users can change.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::functions;
use tdlib_rs::types::AccentColor;

use super::preview::Preview;
use super::{SettingsMsg, card_row, choice_buttons, section_page};
use crate::components::message_bubble::NAME_COLORS;
use crate::features::wallpaper;
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::SharedStore;

const SWATCH: i32 = 32;

pub fn page(store: &SharedStore, toast: &Sender<SettingsMsg>) -> adw::NavigationPage {
    let (own, ids, colors) = {
        let store = store.borrow();
        let ids = if store.own_accent_ids.is_empty() {
            (0..NAME_COLORS.len() as i32).collect()
        } else {
            store.own_accent_ids.clone()
        };
        (store.my_user().cloned(), ids, store.accent_colors.clone())
    };
    let current = own.as_ref().map(|user| user.accent_color_id);
    let emoji = own.map_or(0, |user| user.background_custom_emoji_id);

    let preview = Rc::new(Preview::new(store));
    let built_in = |store: &SharedStore, id: i32| store.borrow().built_in_accent(id);
    preview.update(current.map(|id| built_in(store, id)));

    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(7)
        .max_children_per_line(7)
        .homogeneous(true)
        .row_spacing(16)
        .css_classes(["wallpaper-grid"])
        .build();
    let buttons: Vec<gtk::Button> = ids
        .iter()
        .map(|id| swatch(*id, colors.iter().find(|color| color.id == *id)))
        .collect();
    for button in &buttons {
        grid.append(button);
    }
    let is_busy = Rc::new(Cell::new(false));
    let selected = ids.iter().position(|id| Some(*id) == current);
    let (store, toast) = (store.clone(), toast.clone());
    let shown = preview.clone();
    choice_buttons(&buttons, selected, move |index| {
        let Some(&id) = ids.get(index) else { return };
        shown.update(Some(built_in(&store, id)));
        if is_busy.replace(true) {
            return;
        }
        let (toast, is_busy) = (toast.clone(), is_busy.clone());
        relm4::spawn_local(async move {
            let result = call(functions::set_accent_color(id, emoji, client_id())).await;
            is_busy.set(false);
            toast.emit(SettingsMsg::Toast(match result {
                Ok(()) => gettext("Name color changed"),
                Err(error) => error.to_string(),
            }));
        });
    });

    let group = adw::PreferencesGroup::builder()
        .description(gettext(
            "Others see it on your name in groups and on replies to you. Telegram Premium only.",
        ))
        .build();
    let look = adw::PreferencesGroup::new();
    look.add(&preview.root);
    group.add(&card_row(&gettext("Color"), None, &grid));
    let content = adw::PreferencesPage::new();
    content.add(&look);
    content.add(&group);
    section_page(&gettext("Your Name Color"), &content)
}

/// Up to three colors, which Telegram lays in stripes.
fn swatch(id: i32, color: Option<&AccentColor>) -> gtk::Button {
    let area = gtk::DrawingArea::builder()
        .content_width(SWATCH)
        .content_height(SWATCH)
        .build();
    if let Some(class) = NAME_COLORS.get(id as usize) {
        area.add_css_class(class);
    }
    let shades = color.map(|color| {
        if wallpaper::is_dark() {
            color.dark_theme_colors.clone()
        } else {
            color.light_theme_colors.clone()
        }
    });
    area.set_draw_func(move |area, cairo, width, height| {
        let colors = match &shades {
            Some(shades) if !shades.is_empty() => {
                shades.iter().map(|rgb| wallpaper::rgba(*rgb)).collect()
            }
            _ => vec![area.color()],
        };
        let (width, height) = (f64::from(width), f64::from(height));
        let radius = width.min(height) / 2.0;
        cairo.arc(
            width / 2.0,
            height / 2.0,
            radius,
            0.0,
            std::f64::consts::TAU,
        );
        cairo.clip();
        let stripe = height / colors.len() as f64;
        for (index, color) in colors.iter().enumerate() {
            cairo.set_source_color(color);
            cairo.rectangle(0.0, stripe * index as f64, width, height);
            let _ = cairo.fill();
        }
    });
    let button = gtk::Button::builder()
        .child(&area)
        .css_classes(["flat", "accent-swatch"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let label = gettext("Color {number}").replace("{number}", &(id + 1).to_string());
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button
}
