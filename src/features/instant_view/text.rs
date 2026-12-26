//! The formatted text of a page as Pango markup.

use relm4::gtk::glib;
use tdlib_rs::enums::RichText;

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
}

impl Text {
    pub fn of(text: &RichText) -> Self {
        let mut shown = Self::default();
        shown.add(text, false);
        shown
    }

    pub fn is_empty(&self) -> bool {
        self.markup.trim().is_empty()
    }

    fn add(&mut self, text: &RichText, is_link: bool) {
        match text {
            RichText::Plain(plain) => self.markup.push_str(&glib::markup_escape_text(&plain.text)),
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
            RichText::Reference(link) => {
                let uri = format!("{ANCHOR}{}", link.anchor_name);
                self.link(&uri, &link.text, is_link);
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

pub fn plain(text: &RichText) -> String {
    match text {
        RichText::Plain(plain) => plain.text.clone(),
        RichText::Bold(inner) => plain(&inner.text),
        RichText::Italic(inner) => plain(&inner.text),
        RichText::Underline(inner) => plain(&inner.text),
        RichText::Strikethrough(inner) => plain(&inner.text),
        RichText::Fixed(inner) => plain(&inner.text),
        RichText::Subscript(inner) => plain(&inner.text),
        RichText::Superscript(inner) => plain(&inner.text),
        RichText::Marked(inner) => plain(&inner.text),
        RichText::Url(link) => plain(&link.text),
        RichText::EmailAddress(mail) => plain(&mail.text),
        RichText::PhoneNumber(phone) => plain(&phone.text),
        RichText::AnchorLink(link) => plain(&link.text),
        RichText::Reference(link) => plain(&link.text),
        RichText::Anchor(_) | RichText::Icon(_) => String::new(),
        RichText::RichTexts(several) => several.texts.iter().map(plain).collect(),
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
    } else if links::person(uri).is_some() {
        Target::Chat(uri)
    } else {
        Target::Web(uri)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::{RichTextAnchor, RichTextBold, RichTextPlain, RichTextUrl, RichTexts};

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
        assert_eq!(plain(&nested), "b & c");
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
