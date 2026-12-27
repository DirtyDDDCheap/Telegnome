//! The desktop's media controls and the keyboard's media keys, over MPRIS: GNOME sends the keys
//! to the player that was used last. The name is only taken while there is a sound, so another
//! player gets the keys otherwise.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use relm4::gtk::{gio, glib, prelude::*};

use super::queue::Order;
use super::{Repeat, Status};
use crate::components::sound_controls::RATES;
use crate::features::media::downloads::latest;

const NAME: &str = "org.mpris.MediaPlayer2.telegnome";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const DESKTOP_ENTRY: &str = "dev.ggram.Ggram";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const XML: &str = r#"<node>
  <interface name="org.mpris.MediaPlayer2">
    <method name="Raise"/>
    <method name="Quit"/>
    <property name="CanQuit" type="b" access="read"/>
    <property name="CanRaise" type="b" access="read"/>
    <property name="HasTrackList" type="b" access="read"/>
    <property name="Identity" type="s" access="read"/>
    <property name="DesktopEntry" type="s" access="read"/>
    <property name="SupportedUriSchemes" type="as" access="read"/>
    <property name="SupportedMimeTypes" type="as" access="read"/>
  </interface>
  <interface name="org.mpris.MediaPlayer2.Player">
    <method name="Next"/>
    <method name="Previous"/>
    <method name="Pause"/>
    <method name="PlayPause"/>
    <method name="Stop"/>
    <method name="Play"/>
    <method name="Seek"><arg direction="in" name="Offset" type="x"/></method>
    <method name="SetPosition">
      <arg direction="in" name="TrackId" type="o"/>
      <arg direction="in" name="Position" type="x"/>
    </method>
    <method name="OpenUri"><arg direction="in" name="Uri" type="s"/></method>
    <signal name="Seeked"><arg name="Position" type="x"/></signal>
    <property name="PlaybackStatus" type="s" access="read"/>
    <property name="LoopStatus" type="s" access="readwrite"/>
    <property name="Rate" type="d" access="readwrite"/>
    <property name="Shuffle" type="b" access="readwrite"/>
    <property name="Metadata" type="a{sv}" access="read"/>
    <property name="Volume" type="d" access="readwrite"/>
    <property name="Position" type="x" access="read">
      <annotation name="org.freedesktop.DBus.Property.EmitsChangedSignal" value="false"/>
    </property>
    <property name="MinimumRate" type="d" access="read"/>
    <property name="MaximumRate" type="d" access="read"/>
    <property name="CanGoNext" type="b" access="read"/>
    <property name="CanGoPrevious" type="b" access="read"/>
    <property name="CanPlay" type="b" access="read"/>
    <property name="CanPause" type="b" access="read"/>
    <property name="CanSeek" type="b" access="read"/>
    <property name="CanControl" type="b" access="read"/>
  </interface>
</node>"#;

/// What the desktop is told about when it changes; `Position` it asks for.
const WATCHED: [&str; 9] = [
    "PlaybackStatus",
    "LoopStatus",
    "Rate",
    "Shuffle",
    "Metadata",
    "Volume",
    "CanGoNext",
    "CanGoPrevious",
    "CanSeek",
];

#[derive(Default)]
struct Link {
    is_enabled: Cell<bool>,
    owner: RefCell<Option<gio::OwnerId>>,
    connection: RefCell<Option<gio::DBusConnection>>,
    /// The last values the desktop was told.
    told: RefCell<Vec<(&'static str, glib::Variant)>>,
}

thread_local! {
    static LINK: Link = Link::default();
}

/// The objects stay on the connection; only the name comes and goes.
pub fn init() {
    LINK.with(|link| link.is_enabled.set(true));
}

/// Tells the desktop what changed since the last time.
pub fn refresh() {
    LINK.with(|link| {
        if !link.is_enabled.get() {
            return;
        }
        if super::track().is_none() {
            link.told.take();
            if let Some(owner) = link.owner.take() {
                gio::bus_unown_name(owner);
            }
            return;
        }
        if link.owner.borrow().is_none() {
            link.owner.replace(Some(own_name()));
        }

        let changed = glib::VariantDict::new(None);
        let mut has_changed = false;
        for name in WATCHED {
            let value = player_property(name);
            let mut told = link.told.borrow_mut();
            match told.iter_mut().find(|(told, _)| *told == name) {
                Some((_, told)) if *told == value => continue,
                Some((_, told)) => *told = value.clone(),
                None => told.push((name, value.clone())),
            }
            changed.insert_value(name, &value);
            has_changed = true;
        }
        if !has_changed {
            return;
        }
        if let Some(connection) = link.connection.borrow().as_ref() {
            let invalidated: Vec<String> = Vec::new();
            let _ = connection.emit_signal(
                None,
                PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&glib::Variant::tuple_from_iter([
                    PLAYER.to_variant(),
                    changed.end(),
                    invalidated.to_variant(),
                ])),
            );
        }
    });
}

/// The position jumped, which the desktop doesn't expect.
pub fn seeked(position: Duration) {
    LINK.with(|link| {
        if let Some(connection) = link.connection.borrow().as_ref()
            && link.owner.borrow().is_some()
        {
            let position = (microseconds(position),).to_variant();
            let _ = connection.emit_signal(None, PATH, PLAYER, "Seeked", Some(&position));
        }
    });
}

fn own_name() -> gio::OwnerId {
    gio::bus_own_name(
        gio::BusType::Session,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        |connection, _| {
            LINK.with(|link| {
                if link.connection.borrow().is_none() && register(&connection).is_ok() {
                    link.connection.replace(Some(connection));
                }
            });
        },
        |_, _| {},
        |_, _| {},
    )
}

fn register(connection: &gio::DBusConnection) -> Result<(), glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    for interface in node.interfaces() {
        let _ = connection
            .register_object(PATH, interface)
            .method_call(|_, _, _, _, method, arguments, invocation| {
                // Answered first: what follows may take the name away.
                invocation.return_value(None);
                run(method, &arguments);
            })
            .property(|_, _, _, interface, name| {
                if interface == PLAYER {
                    player_property(name)
                } else {
                    app_property(name)
                }
            })
            .set_property(|_, _, _, _, name, value| {
                set_player_property(name, &value);
                true
            })
            .build()?;
    }
    Ok(())
}

fn run(method: &str, arguments: &glib::Variant) {
    match method {
        "Raise" => {
            if let Some(window) = relm4::main_application().active_window() {
                window.present();
            }
        }
        "Next" => super::next(),
        "Previous" => super::previous(),
        "Pause" => super::pause(),
        "PlayPause" => super::toggle(),
        "Stop" => super::stop(),
        "Play" => super::play(),
        "Seek" => {
            if let Some((offset,)) = arguments.get::<(i64,)>() {
                let position = microseconds(super::position()).saturating_add(offset);
                super::seek(from_microseconds(position));
            }
        }
        "SetPosition" => {
            if let Some((track, position)) = arguments.get::<(glib::variant::ObjectPath, i64)>()
                && track.as_str() == track_path()
            {
                super::seek(from_microseconds(position));
            }
        }
        _ => {}
    }
}

fn app_property(name: &str) -> glib::Variant {
    match name {
        "CanRaise" => true.to_variant(),
        "Identity" => "Telegnome".to_variant(),
        "DesktopEntry" => DESKTOP_ENTRY.to_variant(),
        "SupportedUriSchemes" | "SupportedMimeTypes" => Vec::<String>::new().to_variant(),
        // CanQuit, HasTrackList
        _ => false.to_variant(),
    }
}

fn player_property(name: &str) -> glib::Variant {
    let status = super::status();
    match name {
        "PlaybackStatus" => match status {
            Status::Playing | Status::Loading => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
        .to_variant(),
        "LoopStatus" => match super::repeat() {
            Repeat::Never => "None",
            Repeat::All => "Playlist",
            Repeat::One => "Track",
        }
        .to_variant(),
        "Rate" => super::rate().to_variant(),
        "Shuffle" => (super::order() == Order::Shuffled).to_variant(),
        "Metadata" => metadata(),
        "Volume" => super::volume().to_variant(),
        "Position" => microseconds(super::position()).to_variant(),
        "MinimumRate" => RATES.0.to_variant(),
        "MaximumRate" => RATES.1.to_variant(),
        "CanGoNext" => super::can_step(true).to_variant(),
        "CanGoPrevious" => super::can_step(false).to_variant(),
        "CanSeek" => matches!(status, Status::Playing | Status::Paused).to_variant(),
        // CanPlay, CanPause, CanControl
        _ => true.to_variant(),
    }
}

fn set_player_property(name: &str, value: &glib::Variant) {
    match name {
        "LoopStatus" => super::set_repeat(match value.str() {
            Some("Playlist") => Repeat::All,
            Some("Track") => Repeat::One,
            _ => Repeat::Never,
        }),
        "Shuffle" => super::set_order(if value.get() == Some(true) {
            Order::Shuffled
        } else {
            Order::Normal
        }),
        "Rate" => {
            // The specification: a rate of 0 pauses.
            match value.get::<f64>() {
                Some(0.0) => super::pause(),
                Some(rate) => super::set_rate(rate),
                None => {}
            }
        }
        "Volume" => {
            if let Some(volume) = value.get() {
                super::set_volume(volume);
            }
        }
        _ => {}
    }
}

fn track_path() -> String {
    super::track()
        .and_then(|track| track.message_id())
        .map_or_else(
            || NO_TRACK.to_owned(),
            |id| format!("/dev/ggram/Ggram/track/{id}"),
        )
}

fn metadata() -> glib::Variant {
    let dict = glib::VariantDict::new(None);
    let Some(track) = super::track() else {
        return dict.end();
    };
    if let Ok(path) = glib::variant::ObjectPath::try_from(track_path()) {
        dict.insert_value("mpris:trackid", &path.to_variant());
    }
    dict.insert_value(
        "mpris:length",
        &microseconds(super::duration()).to_variant(),
    );
    dict.insert_value("xesam:title", &track.title.to_variant());
    if !track.artist.is_empty() {
        dict.insert_value("xesam:artist", &vec![track.artist].to_variant());
    }
    let cover = track.cover.map(|cover| latest(&cover).local);
    if let Some(cover) = cover.filter(|cover| cover.is_downloading_completed)
        && let Ok(uri) = glib::filename_to_uri(cover.path, None)
    {
        dict.insert_value("mpris:artUrl", &uri.as_str().to_variant());
    }
    dict.end()
}

fn microseconds(time: Duration) -> i64 {
    i64::try_from(time.as_micros()).unwrap_or(i64::MAX)
}

fn from_microseconds(time: i64) -> Duration {
    Duration::from_micros(u64::try_from(time).unwrap_or_default())
}
