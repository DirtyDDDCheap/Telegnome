//! Picks the place to send: where the user is, or the middle of the map.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use libshumate::prelude::*;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::types::Location;

use super::map::{Map, NEAR, map_button, pin};
use crate::libs::format::format_distance;
use crate::libs::geolocation::Locator;

/// The map's middle differs from the user's place by less when it wasn't moved, in degrees:
/// about a metre.
const SAME_SPOT: f64 = 0.000_01;
/// Shows a continent, until the user finds the place.
const FAR: f64 = 4.0;
const MIDDLE_OF_EUROPE: Location = Location {
    latitude: 49.0,
    longitude: 16.0,
    horizontal_accuracy: 0.0,
};

struct Picker {
    dialog: adw::Dialog,
    map: Map,
    send: adw::ActionRow,
    /// Where the user is, once known.
    own: RefCell<Option<Location>>,
    /// There is no way to know it.
    is_unknown: Cell<bool>,
    /// The user moved the map, so its middle is what they pick.
    is_moved: Cell<bool>,
    is_moving_itself: Cell<bool>,
    on_pick: Box<dyn Fn(Location)>,
}

pub fn present(parent: &impl IsA<gtk::Widget>, on_pick: impl Fn(Location) + 'static) {
    let map = Map::new();
    map.root.set_vexpand(true);
    map.root.add_overlay(&pin());
    let locate = map_button("ggram-location-symbolic", &gettext("My Location"));
    map.buttons.append(&locate);

    let send = adw::ActionRow::builder()
        .activatable(true)
        .use_markup(false)
        .build();
    let icon = gtk::Image::builder()
        .icon_name("ggram-location-symbolic")
        .css_classes(["location-icon"])
        .valign(gtk::Align::Center)
        .build();
    send.add_prefix(&icon);
    let send_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    send_list.append(&send);

    let view = adw::ToolbarView::builder().content(&map.root).build();
    view.add_top_bar(&adw::HeaderBar::new());
    view.add_bottom_bar(&send_list);
    let dialog = adw::Dialog::builder()
        .title(gettext("Location"))
        .content_width(420)
        .content_height(560)
        .child(&view)
        .build();

    let picker = Rc::new(Picker {
        dialog,
        map,
        send,
        own: RefCell::default(),
        is_unknown: Cell::default(),
        is_moved: Cell::default(),
        is_moving_itself: Cell::default(),
        on_pick: Box::new(on_pick),
    });
    picker.go_to(&MIDDLE_OF_EUROPE, FAR);
    picker.show_choice();
    connect(&picker, &locate);

    let weak = Rc::downgrade(&picker);
    let locator = Locator::start(move |location| {
        if let Some(picker) = weak.upgrade() {
            picker.found_user(location);
        }
    });
    // The widgets hold the picker only weakly.
    let open = RefCell::new(Some((picker.clone(), locator)));
    picker.dialog.connect_closed(move |_| {
        open.take();
    });
    picker.dialog.present(Some(parent));
}

fn connect(picker: &Rc<Picker>, locate: &gtk::Button) {
    let of = |act: fn(&Picker)| {
        let weak = Rc::downgrade(picker);
        move || {
            if let Some(picker) = weak.upgrade() {
                act(&picker);
            }
        }
    };
    let viewport = picker.map.viewport();
    let moved = of(Picker::map_moved);
    viewport.connect_latitude_notify(move |_| moved());
    let moved = of(Picker::map_moved);
    viewport.connect_longitude_notify(move |_| moved());
    let show_user = of(Picker::show_user);
    locate.connect_clicked(move |_| show_user());
    let send = of(Picker::send);
    picker.send.connect_activated(move |_| send());
}

impl Picker {
    fn go_to(&self, location: &Location, zoom: f64) {
        self.is_moving_itself.set(true);
        self.map.show(location, zoom);
        self.is_moving_itself.set(false);
    }

    fn map_moved(&self) {
        if self.is_moving_itself.get() {
            return;
        }
        let center = self.map.center();
        let is_at_user = self.own.borrow().as_ref().is_some_and(|own| {
            (own.latitude - center.latitude).abs() < SAME_SPOT
                && (own.longitude - center.longitude).abs() < SAME_SPOT
        });
        if !is_at_user {
            self.is_moved.set(true);
        }
        self.show_choice();
    }

    fn found_user(&self, location: Option<Location>) {
        let Some(location) = location else {
            self.is_unknown.set(true);
            self.show_choice();
            return;
        };

        let dot = gtk::Box::builder().css_classes(["location-dot"]).build();
        self.map.mark(&location, &dot);
        self.own.replace(Some(location));
        if !self.is_moved.get() {
            self.show_user();
        }
    }

    fn show_user(&self) {
        let Some(own) = self.own.borrow().clone() else {
            return;
        };
        self.is_moved.set(false);
        let zoom = self.map.viewport().zoom_level().max(NEAR);
        self.go_to(&own, zoom);
        self.show_choice();
    }

    fn choice(&self) -> Option<Location> {
        if self.is_moved.get() {
            Some(self.map.center())
        } else {
            self.own.borrow().clone()
        }
    }

    fn show_choice(&self) {
        let choice = self.choice();
        let (title, detail) = match &choice {
            Some(place) if self.is_moved.get() => (
                gettext("Send This Location"),
                format!("{:.5}, {:.5}", place.latitude, place.longitude),
            ),
            Some(own) => (
                gettext("Send My Current Location"),
                gettext("Accurate to {distance}")
                    .replace("{distance}", &format_distance(own.horizontal_accuracy)),
            ),
            // Else a careless click would send the place the map starts at.
            None if self.is_unknown.get() => (
                gettext("Send This Location"),
                gettext("Move the map to choose a place"),
            ),
            None => (gettext("Send My Current Location"), gettext("Locating…")),
        };
        self.send.set_title(&title);
        self.send.set_subtitle(&detail);
        self.send.set_sensitive(choice.is_some());
    }

    fn send(&self) {
        if let Some(location) = self.choice() {
            (self.on_pick)(location);
            self.dialog.close();
        }
    }
}
