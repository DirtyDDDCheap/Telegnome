//! The place of a message on a map that can be moved.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::Place;
use super::map::{Map, NEAR, map_button, pin};

pub fn present(parent: &impl IsA<gtk::Widget>, place: &Place) {
    let map = Map::new();
    map.root.set_vexpand(true);
    map.show(&place.location, NEAR);
    map.mark(&place.location, &pin());
    let back = map_button("ggram-location-symbolic", &gettext("Show the Place"));
    let (shown, location) = (map.clone(), place.location.clone());
    back.connect_clicked(move |_| shown.show(&location, NEAR));
    map.buttons.append(&back);

    let open = gtk::Button::builder()
        .label(gettext("Open in Google Maps"))
        .css_classes(["suggested-action", "pill"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    let link = place.link();
    open.connect_clicked(move |button| {
        let window = button.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(&link).launch(window.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
    });

    let title = if place.title.is_empty() {
        gettext("Location")
    } else {
        place.title.clone()
    };
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&title, &place.address))
        .build();
    let view = adw::ToolbarView::builder().content(&map.root).build();
    view.add_top_bar(&header);
    view.add_bottom_bar(&open);
    adw::Dialog::builder()
        .title(title)
        .content_width(560)
        .content_height(560)
        .child(&view)
        .build()
        .present(Some(parent));
}
