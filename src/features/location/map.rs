//! A map that can be moved, with OpenStreetMap's tiles.

use libshumate as shumate;
use libshumate::prelude::*;
use relm4::gtk;
use tdlib_rs::types::Location;

use crate::components::widgets::icon_button;
use gettextrs::gettext;

/// Shows single houses.
pub const NEAR: f64 = 16.0;

#[derive(Clone)]
pub struct Map {
    /// The map with its buttons.
    pub root: gtk::Overlay,
    /// Further buttons go here.
    pub buttons: gtk::Box,
    view: shumate::Map,
    markers: shumate::MarkerLayer,
}

impl Map {
    pub fn new() -> Self {
        let view = shumate::Map::new();
        let viewport = view.viewport().expect("a map has a viewport");
        let sources = shumate::MapSourceRegistry::with_defaults();
        let markers = shumate::MarkerLayer::new(&viewport);
        let license = shumate::License::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .build();
        if let Some(source) = sources.by_id(shumate::MAP_SOURCE_OSM_MAPNIK) {
            view.set_map_source(&source);
            let tiles = shumate::MapLayer::new(&source, &viewport);
            tiles.add_css_class("map-tiles");
            view.add_layer(&tiles);
            license.append_map_source(&source);
        }
        view.add_layer(&markers);

        let buttons = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(12)
            .margin_end(12)
            .build();
        for (icon, name, is_in) in [
            ("list-add-symbolic", gettext("Zoom In"), true),
            ("list-remove-symbolic", gettext("Zoom Out"), false),
        ] {
            let (button, view) = (map_button(icon, &name), view.downgrade());
            button.connect_clicked(move |_| match view.upgrade() {
                Some(view) if is_in => view.zoom_in(),
                Some(view) => view.zoom_out(),
                None => {}
            });
            buttons.append(&button);
        }

        let root = gtk::Overlay::builder()
            .child(&view)
            .css_classes(["map"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        root.add_overlay(&license);
        root.add_overlay(&buttons);
        Self {
            root,
            buttons,
            view,
            markers,
        }
    }

    pub fn viewport(&self) -> shumate::Viewport {
        self.view.viewport().expect("a map has a viewport")
    }

    pub fn center(&self) -> Location {
        let viewport = self.viewport();
        Location {
            latitude: viewport.latitude(),
            longitude: viewport.longitude(),
            horizontal_accuracy: 0.0,
        }
    }

    pub fn show(&self, location: &Location, zoom: f64) {
        let viewport = self.viewport();
        viewport.set_zoom_level(zoom);
        viewport.set_location(location.latitude, location.longitude);
    }

    /// The only mark on the map.
    pub fn mark(&self, location: &Location, child: &impl IsA<gtk::Widget>) {
        self.markers.remove_all();
        let marker = shumate::Marker::builder().child(child).build();
        marker.set_location(location.latitude, location.longitude);
        self.markers.add_marker(&marker);
    }
}

pub fn map_button(icon: &str, name: &str) -> gtk::Button {
    let button = icon_button(icon, name);
    button.set_css_classes(&["circular", "map-button"]);
    button
}

/// The tip is at the middle of the widget, which stays on the place at every zoom.
pub fn pin() -> gtk::Overlay {
    let image = gtk::Image::builder()
        .icon_name("ggram-location-filled-symbolic")
        .pixel_size(PIN_SIZE)
        .margin_bottom(PIN_SIZE)
        .build();
    let hole = gtk::Box::builder()
        .css_classes(["map-pin-hole"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .margin_top(PIN_SIZE * 3 / 10)
        .build();
    let pin = gtk::Overlay::builder()
        .child(&image)
        .css_classes(["map-pin"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .can_target(false)
        .build();
    pin.add_overlay(&hole);
    pin
}

const PIN_SIZE: i32 = 40;
