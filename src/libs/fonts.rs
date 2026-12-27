//! The fonts and the clock chosen on the desktop.

use std::cell::RefCell;

use relm4::adw;
use relm4::gtk::prelude::*;
use relm4::gtk::{self, gdk, gio, glib, pango};

use crate::STYLE_PRIORITY;
use crate::libs::format;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS_INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.gnome.desktop.interface";
const INTERFACE_FONT: &str = "font-name";
const MONOSPACE_FONT: &str = "monospace-font-name";
const CLOCK_FORMAT: &str = "clock-format";
const TIMEOUT_MS: i32 = 1000;

thread_local! {
    static MONOSPACE_FAMILY: RefCell<Option<String>> = const { RefCell::new(None) };
    static MONOSPACE_PROVIDER: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, STYLE_PRIORITY);
        }
        provider
    };
}

/// GTK and libadwaita prefer GSettings to the portal outside a Flatpak or Snap, and in a
/// container or an AppImage it holds the defaults. Synchronous, so the first frame has the fonts.
pub fn follow_desktop() {
    let Ok(portal) = gio::DBusProxy::for_bus_sync(
        gio::BusType::Session,
        gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
        None,
        PORTAL,
        PORTAL_PATH,
        SETTINGS_INTERFACE,
        gio::Cancellable::NONE,
    ) else {
        return;
    };

    for key in [INTERFACE_FONT, MONOSPACE_FONT, CLOCK_FORMAT] {
        let reply = portal.call_sync(
            "Read",
            Some(&(NAMESPACE, key).to_variant()),
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
            gio::Cancellable::NONE,
        );
        if let Ok(reply) = reply {
            use_setting(key, reply.child_value(0));
        }
    }

    portal.connect_g_signal(None, |_, _, signal, values| {
        if signal == "SettingChanged" && values.child_value(0).str() == Some(NAMESPACE) {
            let key = values.child_value(1);
            use_setting(key.str().unwrap_or_default(), values.child_value(2));
        }
    });
    // The signal stops with the proxy, and the settings are followed until the app quits.
    std::mem::forget(portal);
}

/// `Read` wraps the value in one variant more than the signal does.
fn use_setting(key: &str, mut value: glib::Variant) {
    while value.is_type(glib::VariantTy::VARIANT) {
        value = value.child_value(0);
    }
    let Some(value) = value.str() else {
        return;
    };

    match key {
        INTERFACE_FONT => {
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_font_name(Some(value));
            }
        }
        MONOSPACE_FONT => {
            let Some(family) = family_of(value) else {
                return;
            };
            let name = family.replace(['"', '\\'], "");
            MONOSPACE_PROVIDER.with(|provider| {
                provider.load_from_string(&format!(
                    ":root {{ --monospace-font-family: \"{name}\", monospace; }}"
                ));
            });
            MONOSPACE_FAMILY.set(Some(family));
        }
        CLOCK_FORMAT => format::use_12_hours(value == "12h"),
        _ => {}
    }
}

/// The family for code, where a stylesheet can't reach: Pango markup and text tags.
pub fn monospace_family() -> String {
    let family = MONOSPACE_FAMILY.with_borrow(Clone::clone).or_else(|| {
        gtk::is_initialized_main_thread()
            .then(|| family_of(&adw::StyleManager::default().monospace_font_name()))
            .flatten()
    });
    family.map_or_else(
        || "monospace".to_owned(),
        |family| format!("{family}, monospace"),
    )
}

fn family_of(font: &str) -> Option<String> {
    pango::FontDescription::from_string(font)
        .family()
        .map(|family| family.to_string())
}
