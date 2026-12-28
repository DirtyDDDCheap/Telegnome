//! The formatted text of a page as Pango markup.

use relm4::gtk;
use relm4::gtk::glib;
use tdlib_rs::enums::{InlineKeyboardButtonType as ButtonType, RichText};
use tdlib_rs::types::InlineButton;

use super::formula;
use crate::components::custom_emoji::Places;
use crate::components::links;

/// Starts the link to a page that Telegram has an Instant View of.
pub const PAGE_SCHEME: &str = "instant:";
/// Starts the link to a place in the same page.
pub const ANCHOR: &str = "#";

#[derive(Debug, Default, PartialEq)]
pub struct Text {
    pub markup: String,
    /// The names of the places in it that links lead to.
    pub anchors: Vec<String>,
    pub places: Places,
    /// The bytes of the text without its tags.
    length: u32,
}

impl Text {
    pub fn of(text: &RichText) -> Self {
        let mut shown = Self::default();
        shown.add(text, false);
        // Labels show no spaces around a text.
        let trimmed = shown.markup.trim_start();
        let cut = (shown.markup.len() - trimmed.len()) as u32;
        shown.markup = trimmed.trim_end().to_owned();
        let Places { emoji, hidden } = &mut shown.places;
        for place in emoji.iter_mut().map(|(place, _)| place).chain(hidden) {
            *place = place.start.saturating_sub(cut)..place.end.saturating_sub(cut);
        }
        shown
    }

    pub fn is_empty(&self) -> bool {
        self.markup.trim().is_empty()
    }

    fn push(&mut self, text: &str) {
        self.markup.push_str(&glib::markup_escape_text(text));
        self.length += text.len() as u32;
    }

    fn add(&mut self, text: &RichText, is_link: bool) {
        match text {
            RichText::Plain(plain) => self.push(&plain.text),
            RichText::Bold(inner) => self.wrap("b", &inner.text, is_link),
            RichText::Italic(inner) => self.wrap("i", &inner.text, is_link),
            RichText::Underline(inner) => self.wrap("u", &inner.text, is_link),
            RichText::Strikethrough(inner) => self.wrap("s", &inner.text, is_link),
            RichText::Fixed(inner) => self.wrap("tt", &inner.text, is_link),
            RichText::Subscript(inner) => self.wrap("sub", &inner.text, is_link),
            RichText::Superscript(inner) => self.wrap("sup", &inner.text, is_link),
            RichText::Marked(inner) => {
                self.markup
                    .push_str("<span background=\"#ffd54f\" foreground=\"#1f1f21\">");
                self.add(&inner.text, is_link);
                self.markup.push_str("</span>");
            }
            RichText::Url(link) => {
                let scheme = if link.is_cached { PAGE_SCHEME } else { "" };
                self.link(&format!("{scheme}{}", link.url), &link.text, is_link);
            }
            RichText::EmailAddress(mail) => {
                let uri = format!("mailto:{}", mail.email_address);
                self.link(&uri, &mail.text, is_link);
            }
            RichText::PhoneNumber(phone) => {
                let uri = format!("tel:{}", phone.phone_number);
                self.link(&uri, &phone.text, is_link);
            }
            RichText::AnchorLink(link) => {
                let uri = format!("{ANCHOR}{}", link.anchor_name);
                self.link(&uri, &link.text, is_link);
            }
            RichText::ReferenceLink(link) => {
                let uri = format!("{ANCHOR}{}", link.reference_name);
                self.link(&uri, &link.text, is_link);
            }
            RichText::Reference(reference) => {
                self.anchors.push(reference.name.clone());
                self.add(&reference.text, is_link);
            }
            RichText::Mention(mention) => {
                let uri = format!("https://t.me/{}", mention.username);
                self.link(&uri, &mention.text, is_link);
            }
            RichText::MentionName(mention) => {
                self.link(&links::user_link(mention.user_id), &mention.text, is_link);
            }
            RichText::Button(button) => {
                let tdlib_rs::enums::InlineButton::InlineButton(button) = &button.button;
                match button_link(button) {
                    Some(uri) => self.link(&uri, &button.text, is_link),
                    None => self.add(&button.text, is_link),
                }
            }
            RichText::CustomEmoji(emoji) => {
                let start = self.length;
                self.push(&emoji.alternative_text);
                self.places
                    .emoji
                    .push((start..self.length, emoji.custom_emoji_id));
            }
            RichText::MathematicalExpression(math) => {
                let markup = formula::markup(&math.expression);
                let plain = gtk::pango::parse_markup(&markup, '\0').map(|(_, text, _)| text.len());
                self.length += plain.unwrap_or(markup.len()) as u32;
                self.markup.push_str(&markup);
            }
            RichText::Diff(change) => {
                self.wrap("s", &change.old_text, is_link);
                self.add(&change.text, is_link);
            }
            RichText::Spoiler(inner) => {
                let start = self.length;
                self.add(&inner.text, is_link);
                self.places.hidden.push(start..self.length);
            }
            RichText::DateTime(inner) => self.add(&inner.text, is_link),
            RichText::Hashtag(tag) => {
                self.link(&links::tag_link(&tag.hashtag), &tag.text, is_link);
            }
            RichText::Cashtag(tag) => {
                self.link(&links::tag_link(&tag.cashtag), &tag.text, is_link);
            }
            RichText::BankCardNumber(inner) => self.add(&inner.text, is_link),
            RichText::TonAddress(inner) => self.add(&inner.text, is_link),
            RichText::BotCommand(command) => {
                let uri = links::command_link(&command.bot_command);
                self.link(&uri, &command.text, is_link);
            }
            RichText::Anchor(anchor) => self.anchors.push(anchor.name.clone()),
            // Small pictures inside a line.
            RichText::Icon(_) => {}
            RichText::RichTexts(several) => {
                several
                    .texts
                    .iter()
                    .for_each(|text| self.add(text, is_link));
            }
        }
    }

    fn wrap(&mut self, tag: &str, text: &RichText, is_link: bool) {
        self.markup.push_str(&format!("<{tag}>"));
        self.add(text, is_link);
        self.markup.push_str(&format!("</{tag}>"));
    }

    /// GTK takes no link inside of another one.
    fn link(&mut self, uri: &str, text: &RichText, is_link: bool) {
        if is_link {
            return self.add(text, true);
        }
        let uri = glib::markup_escape_text(uri);
        self.markup.push_str(&format!("<a href=\"{uri}\">"));
        self.add(text, true);
        self.markup.push_str("</a>");
    }
}

/// The link that stands for a button; `None` for one that only works in a bot's chat.
pub fn button_link(button: &InlineButton) -> Option<String> {
    match &button.r#type {
        ButtonType::Url(link) => Some(link.url.clone()),
        ButtonType::User(user) => Some(links::user_link(user.user_id)),
        ButtonType::CopyText(copied) => Some(links::copy_link(&copied.text)),
        _ => None,
    }
}

/// What a click on a link in a page does.
#[derive(Debug, PartialEq)]
pub enum Target<'a> {
    /// A place in the same page; empty for its start.
    Place(&'a str),
    Page(&'a str),
    /// Someone or something in Telegram.
    Chat(&'a str),
    Web(&'a str),
}

pub fn target(uri: &str) -> Target<'_> {
    if let Some(name) = uri.strip_prefix(ANCHOR) {
        Target::Place(name)
    } else if let Some(url) = uri.strip_prefix(PAGE_SCHEME) {
        Target::Page(url)
    } else if links::person(uri).is_some() || links::command(uri).is_some() {
        Target::Chat(uri)
    } else {
        Target::Web(uri)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{
        RichTextAnchor, RichTextBold, RichTextCustomEmoji, RichTextPlain, RichTextUrl, RichTexts,
    };

    fn text(text: &str) -> RichText {
        RichText::Plain(RichTextPlain { text: text.into() })
    }

    fn url(url: &str, inner: RichText, is_cached: bool) -> RichText {
        RichText::Url(Box::new(RichTextUrl {
            text: inner,
            url: url.into(),
            is_cached,
        }))
    }

    #[test]
    fn a_link_inside_a_link_keeps_only_its_text() {
        let inner = url("https://b.org", text("b & c"), false);
        let nested = url("https://a.org/?x=1&y=2", inner, true);
        assert_eq!(
            Text::of(&nested).markup,
            "<a href=\"instant:https://a.org/?x=1&amp;y=2\">b &amp; c</a>"
        );
    }

    #[test]
    fn anchors_take_no_place_in_the_text() {
        let several = RichText::RichTexts(RichTexts {
            texts: vec![
                RichText::Anchor(RichTextAnchor { name: "top".into() }),
                RichText::Bold(Box::new(RichTextBold { text: text("Hi") })),
            ],
        });
        let shown = Text::of(&several);
        assert_eq!(shown.markup, "<b>Hi</b>");
        assert_eq!(shown.anchors, ["top"]);
    }

    #[test]
    fn custom_emoji_know_their_place_in_the_shown_text() {
        let emoji = RichText::CustomEmoji(RichTextCustomEmoji {
            custom_emoji_id: 7,
            alternative_text: "😀".into(),
        });
        let several = RichText::RichTexts(RichTexts {
            texts: vec![text(" a & "), emoji],
        });
        let shown = Text::of(&several);
        assert_eq!(shown.markup, "a &amp; 😀");
        assert_eq!(shown.places.emoji, [(4..8, 7)]);
    }

    #[test]
    fn links_lead_to_the_right_place() {
        assert_eq!(target("#notes"), Target::Place("notes"));
        assert_eq!(target("#"), Target::Place(""));
        assert_eq!(
            target("instant:https://a.org"),
            Target::Page("https://a.org")
        );
        assert_eq!(
            target("https://t.me/durov"),
            Target::Chat("https://t.me/durov")
        );
        assert_eq!(target("https://a.org/#b"), Target::Web("https://a.org/#b"));
    }
}
