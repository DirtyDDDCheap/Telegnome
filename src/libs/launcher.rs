//! The number on the app's icon in docks that show one (Dash to Dock, Dash to Panel, Plasma):
//! they all listen for the signal that Ubuntu's Unity introduced.

use std::cell::Cell;
use std::collections::HashMap;

use relm4::gtk::gio::prelude::*;
use relm4::gtk::glib::Variant;

use crate::APP_ID;

pub fn set_count(count: i32) {
    thread_local! {
        static SHOWN: Cell<i32> = const { Cell::new(0) };
    }
    if SHOWN.replace(count) == count {
        return;
    }
    let Some(bus) = relm4::main_application().dbus_connection() else {
        return;
    };
    let properties: HashMap<&str, Variant> = HashMap::from([
        ("count", i64::from(count).to_variant()),
        ("count-visible", (count > 0).to_variant()),
    ]);
    let icon = format!("application://{APP_ID}.desktop");
    let _ = bus.emit_signal(
        None,
        "/dev/ggram/Ggram",
        "com.canonical.Unity.LauncherEntry",
        "Update",
        Some(&(icon, properties).to_variant()),
    );
}
