//! Entity offsets count UTF-16 code units. The text is cut at every entity edge and each
//! piece is wrapped in the tags of the entities covering it, so the markup is always
//! well-formed, even for overlapping entities.

use gettextrs::gettext;
use relm4::gtk::glib;
use tdlib_rs::enums::{MessageContent, TextEntityType};
use tdlib_rs::types::{FormattedText, TextEntity};

use crate::components::custom_emoji::{self, Places};
use crate::components::links;
use crate::libs::fonts;
use crate::modules::message_body::{self, MessageBody};

pub fn content(content: &MessageContent) -> String {
    match MessageBody::of(content) {
        MessageBody::Text(text) => formatted(&text),
        body => glib::markup_escape_text(&body.summary()).into(),
    }
}

pub fn formatted(text: &FormattedText) -> String {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    cuts(text, units.len())
        .windows(2)
        .map(|cut| segment(&units, cut[0], cut[1], &text.entities))
        .collect()
}

/// One line for a small label: only the styles, no links. `fallback` stands in for a message
/// without text.
pub fn preview(text: Option<&FormattedText>, fallback: &str) -> String {
    match text.filter(|text| !text.text.is_empty()) {
        Some(text) => tagged(
            &message_body::formatted_snippet(text),
            |kind, _| match kind {
                kind if is_code(kind) => Some(("<tt>".to_owned(), "</tt>")),
                kind => style_tag(kind),
            },
        ),
        None => glib::markup_escape_text(&message_body::snippet(fallback)).into(),
    }
}

/// The custom emoji and hidden parts of a [`preview`].
pub fn preview_places(text: Option<&FormattedText>) -> Places {
    text.map(|text| custom_emoji::places_in(&message_body::formatted_snippet(text)))
        .unwrap_or_default()
}

/// For pasting into other apps.
pub fn html(text: &FormattedText) -> String {
    let body = tagged(text, |kind, text| match kind {
        kind if is_code(kind) => Some(("<code>".to_owned(), "</code>")),
        kind => style_tag(kind)
            .map(|(open, close)| (open.to_owned(), close))
            .or_else(|| {
                let url = link_target(kind, text)?;
                let url = glib::markup_escape_text(&url);
                Some((format!("<a href=\"{url}\">"), "</a>"))
            }),
    });
    format!("<meta charset=\"utf-8\">{}", body.replace('\n', "<br>"))
}

type Tag = (String, &'static str);

/// `tag` gets the kind of an entity and the entity's whole text.
fn tagged(text: &FormattedText, tag: impl Fn(&TextEntityType, String) -> Option<Tag>) -> String {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    let piece = |start: usize, end: usize| {
        let text_piece = String::from_utf16_lossy(&units[start..end]);
        let mut markup = String::from(glib::markup_escape_text(&text_piece));
        for entity in &text.entities {
            let (from, to) = span(entity, units.len());
            if from > start || end > to {
                continue;
            }
            let entity_text = String::from_utf16_lossy(&units[from..to]);
            if let Some((open, close)) = tag(&entity.r#type, entity_text) {
                markup = format!("{open}{markup}{close}");
            }
        }
        markup
    };
    cuts(text, units.len())
        .windows(2)
        .map(|cut| piece(cut[0], cut[1]))
        .collect()
}

/// Every place where an entity starts or ends, and both ends of the text.
fn cuts(text: &FormattedText, len: usize) -> Vec<usize> {
    let mut cuts = vec![0, len];
    for entity in &text.entities {
        let (start, end) = span(entity, len);
        cuts.extend([start, end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts
}

/// The target of the text's first link: a URL, a text link, a mention or an e-mail address.
pub fn first_link(text: &FormattedText) -> Option<String> {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    text.entities.iter().find_map(|entity| {
        let (start, end) = span(entity, units.len());
        let entity_text = String::from_utf16_lossy(&units[start..end]);
        link_target(&entity.r#type, entity_text)
    })
}

fn span(entity: &TextEntity, len: usize) -> (usize, usize) {
    let start = usize::try_from(entity.offset).unwrap_or(0).min(len);
    let length = usize::try_from(entity.length).unwrap_or(0);
    (start, (start + length).min(len))
}

fn segment(units: &[u16], start: usize, end: usize, entities: &[TextEntity]) -> String {
    let text = String::from_utf16_lossy(&units[start..end]);
    let mut markup = String::from(glib::markup_escape_text(&text));
    let mut link = None;
    let mut code = None;

    for entity in entities {
        let (entity_start, entity_end) = span(entity, units.len());
        if entity_start > start || end > entity_end {
            continue;
        }

        if let Some((open, close)) = style_tag(&entity.r#type) {
            markup = format!("{open}{markup}{close}");
        }
        let entity_text = String::from_utf16_lossy(&units[entity_start..entity_end]);
        if is_code(&entity.r#type) {
            code = Some(entity_text);
            continue;
        }
        link = link.or_else(|| match &entity.r#type {
            TextEntityType::MediaTimestamp(stamp) => Some(links::time_link(stamp.media_timestamp)),
            TextEntityType::Hashtag | TextEntityType::Cashtag => {
                Some(links::tag_link(&entity_text))
            }
            TextEntityType::BotCommand => Some(links::command_link(&entity_text)),
            kind => link_target(kind, entity_text),
        });
    }

    match link {
        Some(url) => format!(
            "<a href=\"{}\">{markup}</a>",
            glib::markup_escape_text(&url)
        ),
        None => match code {
            Some(text) => format!(
                "<a href=\"{}\" title=\"{}\">{markup}</a>",
                links::copy_link(&text),
                glib::markup_escape_text(&gettext("Click to copy"))
            ),
            None => markup,
        },
    }
}

fn is_code(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::Code | TextEntityType::Pre | TextEntityType::PreCode(_)
    )
}

/// The design's monospace style: 14 px (10.5 pt, in Pango units of 1/1024 pt).
fn code_tag() -> String {
    let family = fonts::monospace_family();
    format!(
        "<span font_family=\"{}\" size=\"93%\" underline=\"none\">",
        glib::markup_escape_text(&family)
    )
}

fn style_tag(kind: &TextEntityType) -> Option<Tag> {
    match kind {
        TextEntityType::Bold => Some(("<b>".to_owned(), "</b>")),
        TextEntityType::Italic => Some(("<i>".to_owned(), "</i>")),
        TextEntityType::Underline => Some(("<u>".to_owned(), "</u>")),
        TextEntityType::Strikethrough => Some(("<s>".to_owned(), "</s>")),
        kind if is_code(kind) => Some((code_tag(), "</span>")),
        _ => None,
    }
}

fn link_target(kind: &TextEntityType, text: String) -> Option<String> {
    match kind {
        TextEntityType::Url if text.contains("://") => Some(text),
        TextEntityType::Url => Some(format!("https://{text}")),
        TextEntityType::TextUrl(link) => Some(link.url.clone()),
        TextEntityType::EmailAddress => Some(format!("mailto:{text}")),
        TextEntityType::PhoneNumber => Some(format!("tel:{text}")),
        TextEntityType::Mention => Some(format!("https://t.me/{}", text.trim_start_matches('@'))),
        TextEntityType::MentionName(mention) => Some(links::user_link(mention.user_id)),
        _ => None,
    }
}
