//! Places in messages: the map in a bubble, a bigger one on a click, and picking one to send.

pub mod map;
pub mod picker;
pub mod preview;
pub mod snapshot;

use gettextrs::gettext;
use tdlib_rs::enums::MessageContent;
use tdlib_rs::types::Location;

/// Where a message says someone or something is.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub location: Location,
    /// Of a venue, else empty.
    pub title: String,
    pub address: String,
    /// The sender still shares where they are.
    pub is_live: bool,
}

impl Place {
    pub fn of(content: &MessageContent) -> Option<Self> {
        let at = |location: &Location| Self {
            location: location.clone(),
            title: String::new(),
            address: String::new(),
            is_live: false,
        };
        match content {
            MessageContent::MessageLocation(m) => Some(at(&m.location)),
            MessageContent::MessageLiveLocation(m) => Some(Self {
                title: gettext("Live Location"),
                is_live: m.expires_in > 0,
                ..at(&m.location.location)
            }),
            MessageContent::MessageVenue(m) => Some(Self {
                title: m.venue.title.clone(),
                address: m.venue.address.clone(),
                ..at(&m.venue.location)
            }),
            _ => None,
        }
    }

    fn link(&self) -> String {
        let Location {
            latitude,
            longitude,
            ..
        } = self.location;
        format!("https://maps.google.com/maps?q={latitude:.6},{longitude:.6}")
    }
}
