//! The composer's formatted text. Every Telegram entity is a tag in the text buffer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::{
    FormattedText, TextEntity, TextEntityTypeCustomEmoji, TextEntityTypeTextUrl,
};

use crate::libs::fonts;

type Tags = Vec<(gtk::TextTag, Style)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Style {
    Entity(TextEntityType),
    /// These are only in articles.
    Marked,
    Subscript,
    Superscript,
}

#[derive(Clone)]
pub struct RichText {
    pub buffer: gtk::TextBuffer,
    /// Changes made by code are not reported as typing.
    pub is_programmatic: Rc<Cell<bool>>,
    styles: Rc<Tags>,
    /// Links and entities the composer keeps but can't create: one tag for each.
    others: Rc<RefCell<Tags>>,
    /// Styles switched at the cursor for the text typed next, as indexes into `styles`.
    typing: Rc<RefCell<Option<Vec<usize>>>>,
}

/// What the link dialog edits: character offsets, the text between them and its link.
pub struct LinkTarget {
    pub range: (i32, i32),
    pub text: String,
    pub url: Option<String>,
}

impl RichText {
    pub fn new() -> Self {
        Self::with_styles(&[Style::Entity(TextEntityType::BlockQuote)])
    }

    /// Quotes are blocks there.
    pub fn for_article() -> Self {
        Self::with_styles(&[Style::Marked, Style::Subscript, Style::Superscript])
    }

    fn with_styles(more: &[Style]) -> Self {
        let buffer = gtk::TextBuffer::new(None);
        let styles = [
            TextEntityType::Bold,
            TextEntityType::Italic,
            TextEntityType::Underline,
            TextEntityType::Strikethrough,
            TextEntityType::Code,
            TextEntityType::Spoiler,
        ];
        let styles = styles.map(Style::Entity).into_iter();
        let text = Self {
            styles: Rc::new(
                styles
                    .chain(more.iter().cloned())
                    .map(|style| (add_tag(&buffer, &style), style))
                    .collect(),
            ),
            buffer,
            is_programmatic: Rc::default(),
            others: Rc::default(),
            typing: Rc::default(),
        };
        text.style_typed_text();
        text
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.char_count() == 0
    }

    pub fn clear(&self) {
        self.set(&FormattedText::default());
    }

    pub fn set(&self, text: &FormattedText) {
        let was_programmatic = self.is_programmatic.replace(true);
        self.buffer.set_text(&text.text);
        self.is_programmatic.set(was_programmatic);
        self.typing.take();
        for (tag, _) in self.others.take() {
            self.buffer.tag_table().remove(&tag);
        }

        self.apply_entities(text, 0);
    }

    /// Takes the place of the selection. The text around it keeps its own styles.
    pub fn insert(&self, text: &FormattedText) {
        self.buffer.begin_user_action();
        self.buffer.delete_selection(true, true);
        let start = self.buffer.cursor_position();
        self.buffer.insert_at_cursor(&text.text);
        self.buffer.end_user_action();
        let end = self.buffer.cursor_position();
        self.remove_styles(start, end);
        self.apply_entities(text, start);
    }

    pub fn insert_custom_emoji(&self, emoji: String, custom_emoji_id: i64) {
        let entity = TextEntity {
            offset: 0,
            length: emoji.encode_utf16().count() as i32,
            r#type: TextEntityType::CustomEmoji(TextEntityTypeCustomEmoji { custom_emoji_id }),
        };
        self.insert(&FormattedText {
            text: emoji,
            entities: vec![entity],
        });
    }

    /// `start` is where the text begins in the buffer.
    fn apply_entities(&self, text: &FormattedText, start: i32) {
        let units: Vec<u16> = text.text.encode_utf16().collect();
        let to_chars = |offset: i32| {
            let end = usize::try_from(offset).unwrap_or(0).min(units.len());
            start + String::from_utf16_lossy(&units[..end]).chars().count() as i32
        };
        for entity in text.entities.iter().filter(|e| !is_automatic(&e.r#type)) {
            let start = to_chars(entity.offset);
            let end = to_chars(entity.offset + entity.length);
            self.apply(&Style::Entity(entity.r#type.clone()), start, end);
        }
    }

    /// The text without the spaces around it.
    pub fn get(&self) -> FormattedText {
        let (start, end) = self.buffer.bounds();
        let full = self.buffer.text(&start, &end, true);
        let text = full.trim();
        let first = leading_spaces(&full);

        // Telegram counts UTF-16 units, the buffer counts characters.
        let mut offsets = vec![0];
        for c in text.chars() {
            offsets.push(offsets[offsets.len() - 1] + c.len_utf16() as i32);
        }
        let last = offsets.len() as i32 - 1;

        let mut entities = Vec::new();
        for (tag, style) in self.tags() {
            let Style::Entity(kind) = style else { continue };
            for (start, end) in self.ranges(&tag) {
                let start = offsets[(start - first).clamp(0, last) as usize];
                let end = offsets[(end - first).clamp(0, last) as usize];
                if start < end {
                    entities.push(TextEntity {
                        offset: start,
                        length: end - start,
                        r#type: kind.clone(),
                    });
                }
            }
        }
        entities.sort_by_key(|entity| (entity.offset, -entity.length));
        FormattedText {
            text: text.to_owned(),
            entities,
        }
    }

    /// Switches a style of the selection, or of what is typed next. Quotes take whole lines.
    pub fn toggle(&self, kind: &TextEntityType) {
        self.toggle_style(&Style::Entity(kind.clone()));
    }

    pub fn toggle_style(&self, kind: &Style) {
        let is_line = matches!(kind, Style::Entity(kind) if is_quote(kind));
        let (start, end) = if is_line {
            self.lines()
        } else {
            self.selection()
        };
        let Some(index) = self.styles.iter().position(|(_, style)| style == kind) else {
            return;
        };

        if start == end {
            let mut typing = self
                .typing
                .take()
                .unwrap_or_else(|| styles_before(&self.buffer, &self.styles, start));
            if typing.contains(&index) {
                typing.retain(|style| *style != index);
            } else {
                typing.retain(|style| !clashes(&self.styles[*style].1, kind));
                typing.push(index);
            }
            self.typing.replace(Some(typing));
            return;
        }

        let tag = &self.styles[index].0;
        if self.is_covered(tag, start, end) {
            self.buffer.remove_tag(tag, &self.at(start), &self.at(end));
        } else {
            self.apply(kind, start, end);
        }
    }

    pub fn clear_formatting(&self) {
        let (start, end) = self.selection();
        if start == end {
            self.typing.replace(Some(Vec::new()));
        } else {
            self.remove_styles(start, end);
        }
    }

    fn remove_styles(&self, start: i32, end: i32) {
        for (tag, _) in self.tags() {
            self.buffer.remove_tag(&tag, &self.at(start), &self.at(end));
        }
    }

    pub fn styles_at(&self, place: &gtk::TextIter) -> Vec<Style> {
        let tags = self.tags().into_iter();
        tags.filter(|(tag, _)| place.has_tag(tag))
            .map(|(_, style)| style)
            .collect()
    }

    /// The link under the cursor or the selection, or else the selected text.
    pub fn link_target(&self) -> LinkTarget {
        let (start, end) = self.selection();
        let link = self.others.borrow().iter().find_map(|(tag, kind)| {
            let Style::Entity(TextEntityType::TextUrl(link)) = kind else {
                return None;
            };
            let mut ranges = self.ranges(tag).into_iter();
            let range = ranges.find(|(from, to)| *from <= start && end <= *to)?;
            Some((range, link.url.clone()))
        });
        let (range, url) = match link {
            Some((range, url)) => (range, Some(url)),
            None => ((start, end), None),
        };
        let text = self
            .buffer
            .text(&self.at(range.0), &self.at(range.1), true)
            .into();
        LinkTarget { range, text, url }
    }

    /// Without a `url` the text stays and stops being a link.
    pub fn set_link(&self, target: &LinkTarget, text: &str, url: Option<String>) {
        let (start, mut end) = target.range;
        if text != target.text {
            self.buffer.begin_user_action();
            self.buffer.delete(&mut self.at(start), &mut self.at(end));
            self.buffer.insert(&mut self.at(start), text);
            self.buffer.end_user_action();
            end = start + text.chars().count() as i32;
        }

        let kind = Style::Entity(TextEntityType::TextUrl(TextEntityTypeTextUrl {
            url: url.clone().unwrap_or_default(),
        }));
        if url.is_some() {
            self.apply(&kind, start, end);
        } else {
            self.remove_clashing(&kind, start, end);
        }
        self.buffer.place_cursor(&self.at(end));
    }

    pub fn apply(&self, kind: &Style, start: i32, end: i32) {
        self.remove_clashing(kind, start, end);
        let style = self.styles.iter().find(|(_, style)| style == kind);
        let tag = style.map_or_else(
            || {
                let tag = add_tag(&self.buffer, kind);
                self.others.borrow_mut().push((tag.clone(), kind.clone()));
                tag
            },
            |(tag, _)| tag.clone(),
        );
        self.buffer.apply_tag(&tag, &self.at(start), &self.at(end));
    }

    fn remove_clashing(&self, kind: &Style, start: i32, end: i32) {
        for (tag, other) in self.tags() {
            if clashes(kind, &other) {
                self.buffer.remove_tag(&tag, &self.at(start), &self.at(end));
            }
        }
    }

    /// Typed text continues the styles before it, unless they were switched at the cursor.
    fn style_typed_text(&self) {
        let (styles, typing) = (self.styles.clone(), self.typing.clone());
        let is_programmatic = self.is_programmatic.clone();
        self.buffer.connect_local("insert-text", true, move |args| {
            let buffer = args[0].get::<gtk::TextBuffer>().ok()?;
            let end = args[1].get::<gtk::TextIter>().ok()?;
            let length = args[2].get::<&str>().ok()?.chars().count() as i32;
            if is_programmatic.get() {
                return None;
            }

            let start = end.offset() - length;
            let from = buffer.iter_at_offset(start);
            let switched = typing.take();
            let active = switched
                .clone()
                .unwrap_or_else(|| styles_before(&buffer, &styles, start));
            for (index, (tag, _)) in styles.iter().enumerate() {
                if active.contains(&index) {
                    buffer.apply_tag(tag, &from, &end);
                } else if switched.is_some() {
                    buffer.remove_tag(tag, &from, &end);
                }
            }
            None
        });

        let typing = self.typing.clone();
        self.buffer.connect_mark_set(move |_, _, mark| {
            if mark.name().as_deref() == Some("insert") {
                typing.take();
            }
        });
    }

    pub fn has_custom_emoji(&self) -> bool {
        let others = self.others.borrow();
        others
            .iter()
            .any(|(_, kind)| custom_emoji_id(kind).is_some())
    }

    /// Where each one starts, its id and its tag.
    pub fn custom_emoji(&self) -> Vec<(gtk::TextIter, i64, gtk::TextTag)> {
        let others = self.others.borrow();
        let emoji = others.iter().filter_map(|(tag, kind)| {
            let id = custom_emoji_id(kind)?;
            let (start, _) = self.ranges(tag).into_iter().next()?;
            Some((self.at(start), id, tag.clone()))
        });
        emoji.collect()
    }

    fn tags(&self) -> Tags {
        let mut tags = (*self.styles).clone();
        tags.extend(self.others.borrow().iter().cloned());
        tags
    }

    fn at(&self, offset: i32) -> gtk::TextIter {
        self.buffer.iter_at_offset(offset)
    }

    fn ranges(&self, tag: &gtk::TextTag) -> Vec<(i32, i32)> {
        let mut iter = self.buffer.start_iter();
        let mut start = iter.has_tag(tag).then_some(0);
        let mut ranges = Vec::new();
        while iter.forward_to_tag_toggle(Some(tag)) {
            match start.take() {
                Some(start) => ranges.push((start, iter.offset())),
                None => start = Some(iter.offset()),
            }
        }
        if let Some(start) = start {
            ranges.push((start, self.buffer.char_count()));
        }
        ranges
    }

    fn is_covered(&self, tag: &gtk::TextTag, start: i32, end: i32) -> bool {
        (start..end).all(|offset| {
            let iter = self.at(offset);
            iter.has_tag(tag) || iter.char().is_whitespace()
        })
    }

    /// Offsets of the selection without the spaces around it, or of the cursor twice.
    fn selection(&self) -> (i32, i32) {
        let Some((start, end)) = self.buffer.selection_bounds() else {
            let cursor = self.buffer.cursor_position();
            return (cursor, cursor);
        };

        let text = self.buffer.text(&start, &end, true);
        let length = text.trim().chars().count() as i32;
        if length == 0 {
            return (start.offset(), end.offset());
        }
        let start = start.offset() + leading_spaces(&text);
        (start, start + length)
    }

    fn lines(&self) -> (i32, i32) {
        let (start, end) = self.selection();
        let (mut start, mut end) = (self.at(start), self.at(end));
        start.set_line_offset(0);
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        (start.offset(), end.offset())
    }
}

fn custom_emoji_id(style: &Style) -> Option<i64> {
    match style {
        Style::Entity(TextEntityType::CustomEmoji(emoji)) => Some(emoji.custom_emoji_id),
        _ => None,
    }
}

fn leading_spaces(text: &str) -> i32 {
    text.chars().take_while(|c| c.is_whitespace()).count() as i32
}

fn styles_before(buffer: &gtk::TextBuffer, styles: &Tags, offset: i32) -> Vec<usize> {
    if offset == 0 {
        return Vec::new();
    }
    let before = buffer.iter_at_offset(offset - 1);
    let tags = styles.iter().enumerate();
    tags.filter(|(_, (tag, _))| before.has_tag(tag))
        .map(|(index, _)| index)
        .collect()
}

fn add_tag(buffer: &gtk::TextBuffer, style: &Style) -> gtk::TextTag {
    let tag = gtk::TextTag::new(None);
    match style {
        Style::Entity(kind) => style_tag(&tag, kind),
        // As messages show it.
        Style::Marked => {
            tag.set_background(Some("#ffd54f"));
            tag.set_foreground(Some("#1f1f21"));
        }
        Style::Subscript => {
            tag.set_rise(-3 * gtk::pango::SCALE);
            tag.set_scale(0.8);
        }
        Style::Superscript => {
            tag.set_rise(5 * gtk::pango::SCALE);
            tag.set_scale(0.8);
        }
    }
    buffer.tag_table().add(&tag);
    tag
}

fn style_tag(tag: &gtk::TextTag, kind: &TextEntityType) {
    let shade = gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 0.25);
    match kind {
        TextEntityType::Bold => tag.set_weight(700),
        TextEntityType::Italic => tag.set_style(gtk::pango::Style::Italic),
        TextEntityType::Underline => tag.set_underline(gtk::pango::Underline::Single),
        TextEntityType::Strikethrough => tag.set_strikethrough(true),
        TextEntityType::Spoiler => tag.set_background_rgba(Some(&shade)),
        TextEntityType::TextUrl(_) | TextEntityType::MentionName(_) => {
            let style = adw::StyleManager::default();
            let accent = style.accent_color().to_standalone_rgba(style.is_dark());
            tag.set_foreground_rgba(Some(&accent));
        }
        kind if is_code(kind) => tag.set_family(Some(&fonts::monospace_family())),
        kind if is_quote(kind) => {
            tag.set_left_margin(16);
            tag.set_paragraph_background_rgba(Some(&shade));
        }
        _ => {}
    }
}

/// Telegram finds these in the text by itself.
fn is_automatic(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::Mention
            | TextEntityType::Hashtag
            | TextEntityType::Cashtag
            | TextEntityType::BotCommand
            | TextEntityType::Url
            | TextEntityType::EmailAddress
            | TextEntityType::PhoneNumber
            | TextEntityType::BankCardNumber
            | TextEntityType::MediaTimestamp(_)
    )
}

fn is_code(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::Code | TextEntityType::Pre | TextEntityType::PreCode(_)
    )
}

fn is_quote(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::BlockQuote | TextEntityType::ExpandableBlockQuote
    )
}

fn is_link(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::TextUrl(_) | TextEntityType::MentionName(_)
    )
}

/// Telegram's rules: code takes no other style, and quotes and links don't nest.
fn clashes(a: &Style, b: &Style) -> bool {
    let (Style::Entity(a), Style::Entity(b)) = (a, b) else {
        let is_script = |style: &Style| matches!(style, Style::Subscript | Style::Superscript);
        return is_script(a) && is_script(b) && a != b;
    };
    if is_quote(a) || is_quote(b) {
        return is_quote(a) && is_quote(b) && a != b;
    }
    (is_link(a) && is_link(b)) || ((is_code(a) || is_code(b)) && a != b)
}
