//! The link or code that a message's menu opened on: its Copy item copies only that, as in
//! Telegram for macOS.

use gettextrs::{gettext, pgettext};
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{graphene, pango};
use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::FormattedText;

use super::MessageRow;
use crate::components::links;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Link,
    Email,
    Phone,
    Username,
    Hashtag,
    Command,
    Code,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinkPart {
    kind: Kind,
    pub text: String,
}

impl LinkPart {
    /// `x` and `y` are in the bubble.
    pub fn at(bubble: &gtk::Widget, x: f64, y: f64, row: &MessageRow) -> Option<Self> {
        let picked = bubble.pick(x, y, gtk::PickFlags::DEFAULT)?;
        let label = picked.downcast::<gtk::Label>().ok()?;
        let shown = row.folded_formatted();
        if label.text() != shown.text {
            // A rich message or a link's card: only the link itself is known.
            return of_uri(&label.current_uri()?);
        }
        let place = graphene::Point::new(x as f32, y as f32);
        let place = bubble.compute_point(&label, &place)?;
        in_text(&shown, index_at(&label, &place)?)
    }

    pub fn copy_label(&self) -> String {
        match self.kind {
            // Beside "Copy Message Link".
            Kind::Link => pgettext("Message menu", "Copy Link"),
            Kind::Email => gettext("Copy Email"),
            Kind::Phone => gettext("Copy Phone Number"),
            Kind::Username => gettext("Copy Username"),
            Kind::Hashtag => gettext("Copy Hashtag"),
            Kind::Command => gettext("Copy Command"),
            Kind::Code => gettext("Copy Code"),
        }
    }
}

/// `None` beside the text, such as after the end of a line.
fn index_at(label: &gtk::Label, place: &graphene::Point) -> Option<usize> {
    let (left, top) = label.layout_offsets();
    let units = |at: f32, offset: i32| ((at - offset as f32) * pango::SCALE as f32) as i32;
    let (is_inside, index, _) = label
        .layout()
        .xy_to_index(units(place.x(), left), units(place.y(), top));
    usize::try_from(index).ok().filter(|_| is_inside)
}

/// `index` is in bytes, the entities count UTF-16 units.
fn in_text(text: &FormattedText, index: usize) -> Option<LinkPart> {
    let at = text.text.get(..index)?.encode_utf16().count();
    let units: Vec<u16> = text.text.encode_utf16().collect();
    text.entities.iter().find_map(|entity| {
        let start = usize::try_from(entity.offset).ok()?;
        let end = start + usize::try_from(entity.length).ok()?;
        if !(start..end).contains(&at) {
            return None;
        }
        let shown = String::from_utf16_lossy(units.get(start..end)?);
        let (kind, text) = match &entity.r#type {
            TextEntityType::Url => (Kind::Link, shown),
            TextEntityType::TextUrl(link) => (Kind::Link, link.url.clone()),
            TextEntityType::EmailAddress => (Kind::Email, shown),
            TextEntityType::PhoneNumber => (Kind::Phone, shown),
            TextEntityType::Mention => (Kind::Username, shown),
            TextEntityType::Hashtag | TextEntityType::Cashtag => (Kind::Hashtag, shown),
            TextEntityType::BotCommand => (Kind::Command, shown),
            TextEntityType::Code | TextEntityType::Pre | TextEntityType::PreCode(_) => {
                (Kind::Code, shown)
            }
            _ => return None,
        };
        Some(LinkPart { kind, text })
    })
}

fn of_uri(uri: &str) -> Option<LinkPart> {
    let (kind, text) = if let Some(code) = links::text_to_copy(uri) {
        (Kind::Code, code)
    } else if let Some(tag) = links::tag(uri) {
        (Kind::Hashtag, tag)
    } else if let Some(command) = links::command(uri) {
        (Kind::Command, command)
    } else if let Some(address) = uri.strip_prefix("mailto:") {
        (Kind::Email, address.to_owned())
    } else if let Some(number) = uri.strip_prefix("tel:") {
        (Kind::Phone, number.to_owned())
    } else if ["http://", "https://"].iter().any(|it| uri.starts_with(it)) {
        (Kind::Link, uri.to_owned())
    } else {
        return None;
    };
    Some(LinkPart { kind, text })
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::TextEntity;

    use super::*;

    #[test]
    fn a_click_finds_the_link_under_it() {
        // The emoji takes two units and four bytes.
        let text = "😀 Пиши на me@example.com або /help";
        let part = |shown: &str, kind| {
            let start = text.find(shown).unwrap_or_default();
            TextEntity {
                offset: text[..start].encode_utf16().count() as i32,
                length: shown.encode_utf16().count() as i32,
                r#type: kind,
            }
        };
        let formatted = FormattedText {
            text: text.to_owned(),
            entities: vec![
                part("на me@example.com", TextEntityType::Bold),
                part("me@example.com", TextEntityType::EmailAddress),
                part("/help", TextEntityType::BotCommand),
            ],
        };
        let at = |shown: &str| in_text(&formatted, text.find(shown).unwrap_or_default());
        let found = |kind, text: &str| {
            let text = text.to_owned();
            Some(LinkPart { kind, text })
        };
        assert_eq!(at("me@"), found(Kind::Email, "me@example.com"));
        assert_eq!(at(".com"), found(Kind::Email, "me@example.com"));
        assert_eq!(at("help"), found(Kind::Command, "/help"));
        assert_eq!(at("на"), None);
        assert_eq!(at(" або"), None);
    }

    #[test]
    fn a_link_alone_tells_what_to_copy() {
        let text = |uri: &str| of_uri(uri).map(|part| part.text);
        assert_eq!(
            text("mailto:me@example.com").as_deref(),
            Some("me@example.com")
        );
        assert_eq!(
            text(&links::command_link("/a@b_bot")).as_deref(),
            Some("/a@b_bot")
        );
        assert_eq!(text(&links::user_link(5)), None);
    }
}
