//! Telegram's formatted text of a paragraph, in and out of a text buffer.

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::{RichText as Rich, TextEntityType as Entity};
use tdlib_rs::types;

use super::document::{SOFT_BREAK, plain, several};
use crate::components::composer::rich_text::{RichText, Style};

/// Puts the text at the end of the buffer. `on_object` places what isn't text, such as a formula.
pub fn append(target: &RichText, text: &Rich, on_object: &mut dyn FnMut(&Rich)) {
    add(target, text, &mut Vec::new(), on_object);
}

fn add(target: &RichText, text: &Rich, styles: &mut Vec<Style>, on_object: &mut dyn FnMut(&Rich)) {
    let mut within = |style: Style, inner: &Rich| {
        styles.push(style);
        add(target, inner, styles, on_object);
        styles.pop();
    };
    match text {
        Rich::Plain(plain) => push(target, &plain.text, styles),
        Rich::RichTexts(several) => {
            for text in &several.texts {
                add(target, text, styles, on_object);
            }
        }
        Rich::Bold(inner) => within(Style::Entity(Entity::Bold), &inner.text),
        Rich::Italic(inner) => within(Style::Entity(Entity::Italic), &inner.text),
        Rich::Underline(inner) => within(Style::Entity(Entity::Underline), &inner.text),
        Rich::Strikethrough(inner) => within(Style::Entity(Entity::Strikethrough), &inner.text),
        Rich::Spoiler(inner) => within(Style::Entity(Entity::Spoiler), &inner.text),
        Rich::Fixed(inner) => within(Style::Entity(Entity::Code), &inner.text),
        Rich::Marked(inner) => within(Style::Marked, &inner.text),
        Rich::Subscript(inner) => within(Style::Subscript, &inner.text),
        Rich::Superscript(inner) => within(Style::Superscript, &inner.text),
        Rich::Url(link) => {
            let url = link.url.clone();
            let link_to = Entity::TextUrl(types::TextEntityTypeTextUrl { url });
            within(Style::Entity(link_to), &link.text);
        }
        Rich::MentionName(mention) => {
            let user_id = mention.user_id;
            let person = Entity::MentionName(types::TextEntityTypeMentionName { user_id });
            within(Style::Entity(person), &mention.text);
        }
        Rich::CustomEmoji(emoji) => {
            let custom_emoji_id = emoji.custom_emoji_id;
            let picture = Entity::CustomEmoji(types::TextEntityTypeCustomEmoji { custom_emoji_id });
            within(Style::Entity(picture), &plain(&emoji.alternative_text));
        }
        // Telegram finds these by itself when the article is sent.
        Rich::Mention(inner) => add(target, &inner.text, styles, on_object),
        Rich::Hashtag(inner) => add(target, &inner.text, styles, on_object),
        Rich::Cashtag(inner) => add(target, &inner.text, styles, on_object),
        Rich::BankCardNumber(inner) => add(target, &inner.text, styles, on_object),
        Rich::TonAddress(inner) => add(target, &inner.text, styles, on_object),
        Rich::BotCommand(inner) => add(target, &inner.text, styles, on_object),
        Rich::EmailAddress(inner) => add(target, &inner.text, styles, on_object),
        Rich::PhoneNumber(inner) => add(target, &inner.text, styles, on_object),
        Rich::DateTime(_)
        | Rich::MathematicalExpression(_)
        | Rich::Button(_)
        | Rich::Icon(_)
        | Rich::Diff(_)
        | Rich::Reference(_)
        | Rich::ReferenceLink(_)
        | Rich::Anchor(_)
        | Rich::AnchorLink(_) => on_object(text),
    }
}

fn push(target: &RichText, text: &str, styles: &[Style]) {
    let start = target.buffer.char_count();
    target.buffer.insert(&mut target.buffer.end_iter(), text);
    let end = target.buffer.char_count();
    for style in styles {
        target.apply(style, start, end);
    }
}

/// The text between two places. `object_at` knows what stands at an anchor.
pub fn read(
    source: &RichText,
    start: &gtk::TextIter,
    end: &gtk::TextIter,
    object_at: &dyn Fn(&gtk::TextChildAnchor) -> Option<Rich>,
) -> Rich {
    let mut parts: Vec<(Option<Style>, Rich)> = Vec::new();
    let mut at = *start;
    while at < *end {
        if let Some(anchor) = at.child_anchor() {
            parts.extend(object_at(&anchor).map(|object| (None, object)));
            at.forward_char();
            continue;
        }
        let mut stop = at;
        stop.forward_char();
        while stop < *end
            && !stop.toggles_tag(None::<&gtk::TextTag>)
            && stop.child_anchor().is_none()
        {
            stop.forward_char();
        }
        let text = source.buffer.text(&at, &stop, true);
        let (links, mut styles): (Vec<_>, Vec<_>) =
            source.styles_at(&at).into_iter().partition(is_link);
        // Innermost: it stands for the text itself.
        styles.sort_by_key(|style| !matches!(style, Style::Entity(Entity::CustomEmoji(_))));
        let text = plain(text.replace(SOFT_BREAK, "\n"));
        let styled = styles.into_iter().fold(text, wrap);
        parts.push((links.into_iter().next(), styled));
        at = stop;
    }

    // A link stays one, also when a part of it is bold.
    let mut texts = Vec::new();
    let mut parts = parts.into_iter().peekable();
    while let Some((link, text)) = parts.next() {
        let Some(link) = link else {
            texts.push(text);
            continue;
        };
        let mut inside = vec![text];
        while let Some((_, text)) = parts.next_if(|(other, _)| other.as_ref() == Some(&link)) {
            inside.push(text);
        }
        texts.push(wrap(several(inside), link));
    }
    several(texts)
}

fn is_link(style: &Style) -> bool {
    matches!(
        style,
        Style::Entity(Entity::TextUrl(_) | Entity::MentionName(_))
    )
}

fn wrap(text: Rich, style: Style) -> Rich {
    match style {
        Style::Marked => Rich::Marked(Box::new(types::RichTextMarked { text })),
        Style::Subscript => Rich::Subscript(Box::new(types::RichTextSubscript { text })),
        Style::Superscript => Rich::Superscript(Box::new(types::RichTextSuperscript { text })),
        Style::Entity(entity) => match entity {
            Entity::Bold => Rich::Bold(Box::new(types::RichTextBold { text })),
            Entity::Italic => Rich::Italic(Box::new(types::RichTextItalic { text })),
            Entity::Underline => Rich::Underline(Box::new(types::RichTextUnderline { text })),
            Entity::Strikethrough => {
                Rich::Strikethrough(Box::new(types::RichTextStrikethrough { text }))
            }
            Entity::Spoiler => Rich::Spoiler(Box::new(types::RichTextSpoiler { text })),
            Entity::Code | Entity::Pre | Entity::PreCode(_) => {
                Rich::Fixed(Box::new(types::RichTextFixed { text }))
            }
            Entity::TextUrl(link) => Rich::Url(Box::new(types::RichTextUrl {
                text,
                url: link.url,
                is_cached: false,
            })),
            Entity::MentionName(mention) => {
                Rich::MentionName(Box::new(types::RichTextMentionName {
                    text,
                    user_id: mention.user_id,
                }))
            }
            Entity::CustomEmoji(emoji) => Rich::CustomEmoji(types::RichTextCustomEmoji {
                custom_emoji_id: emoji.custom_emoji_id,
                alternative_text: crate::modules::rich_message::plain(&text),
            }),
            _ => text,
        },
    }
}
