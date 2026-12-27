//! Where this computer is, from GeoClue, which GNOME's location switch turns off and which asks
//! the user before the first answer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::types::Location;

use crate::APP_ID;

const SERVICE: &str = "org.freedesktop.GeoClue2";
const MANAGER: &str = "org.freedesktop.GeoClue2.Manager";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const CLIENT: &str = "org.freedesktop.GeoClue2.Client";
const LOCATION: &str = "org.freedesktop.GeoClue2.Location";
const SET_PROPERTY: &str = "org.freedesktop.DBus.Properties.Set";
/// `GClueAccuracyLevel`: as exact as the computer can.
const EXACT: u32 = 8;

/// Follows the position until it is dropped.
pub struct Locator {
    client: Rc<RefCell<Option<gio::DBusProxy>>>,
    is_dropped: Rc<Cell<bool>>,
}

impl Locator {
    /// `on_change` gets `None` when there is no position to get.
    pub fn start(on_change: impl Fn(Option<Location>) + Clone + 'static) -> Self {
        let locator = Self {
            client: Rc::default(),
            is_dropped: Rc::default(),
        };
        let (client, is_dropped) = (locator.client.clone(), locator.is_dropped.clone());
        relm4::spawn_local(async move {
            let started = match connect(on_change.clone()).await {
                Ok(_) if is_dropped.get() => return,
                Ok(proxy) => {
                    client.replace(Some(proxy.clone()));
                    // The user may take their time to answer the question.
                    call(&proxy, "Start", None).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = started
                && !is_dropped.get()
            {
                glib::g_warning!("ggram", "no position: {error}");
                on_change(None);
            }
        });
        locator
    }
}

impl Drop for Locator {
    fn drop(&mut self) {
        self.is_dropped.set(true);
        if let Some(client) = self.client.take() {
            relm4::spawn_local(async move { call(&client, "Stop", None).await.map(drop) });
        }
    }
}

async fn connect(
    on_change: impl Fn(Option<Location>) + Clone + 'static,
) -> Result<gio::DBusProxy, glib::Error> {
    let manager = proxy(MANAGER_PATH, MANAGER).await?;
    let path = call(&manager, "GetClient", None).await?.child_value(0);
    let client = proxy(path.str().unwrap_or_default(), CLIENT).await?;
    for (name, value) in [
        ("DesktopId", APP_ID.to_variant()),
        ("RequestedAccuracyLevel", EXACT.to_variant()),
    ] {
        let value = glib::Variant::from_variant(&value);
        let arguments =
            glib::Variant::tuple_from_iter([CLIENT.to_variant(), name.to_variant(), value]);
        call(&client, SET_PROPERTY, Some(&arguments)).await?;
    }
    // `connect_g_signal` wants a closure for any thread.
    client.connect_local("g-signal::LocationUpdated", false, move |values| {
        let change = values.get(3)?.get::<glib::Variant>().ok()?;
        let (path, on_change) = (change.child_value(1), on_change.clone());
        relm4::spawn_local(async move {
            let place = proxy(path.str().unwrap_or_default(), LOCATION).await;
            if let Some(location) = place.ok().and_then(|place| location_of(&place)) {
                on_change(Some(location));
            }
        });
        None
    });
    Ok(client)
}

async fn proxy(path: &str, interface: &str) -> Result<gio::DBusProxy, glib::Error> {
    gio::DBusProxy::for_bus_future(
        gio::BusType::System,
        gio::DBusProxyFlags::NONE,
        None,
        SERVICE,
        path,
        interface,
    )
    .await
}

async fn call(
    proxy: &gio::DBusProxy,
    method: &str,
    arguments: Option<&glib::Variant>,
) -> Result<glib::Variant, glib::Error> {
    proxy
        .call_future(method, arguments, gio::DBusCallFlags::NONE, i32::MAX)
        .await
}

fn location_of(place: &gio::DBusProxy) -> Option<Location> {
    let number = |name| place.cached_property(name)?.get::<f64>();
    Some(Location {
        latitude: number("Latitude")?,
        longitude: number("Longitude")?,
        horizontal_accuracy: number("Accuracy").unwrap_or_default(),
    })
}
