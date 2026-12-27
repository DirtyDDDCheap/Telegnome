//! Cutting and joining Telegram's formatted texts, whose entities count UTF-16 units.

use std::ops::Range;

use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::{FormattedText, TextEntity};

use crate::components::custom_emoji::byte_at;

pub fn plain(text: &str) -> FormattedText {
    FormattedText {
        text: text.to_owned(),
        entities: Vec::new(),
    }
}

pub fn utf16_len(text: &str) -> i32 {
    text.encode_utf16().count() as i32
}

/// The `selected` part that starts at the character `start`, without the spaces around it,
/// and its place in UTF-16 units. `None` when the text has something else there.
pub fn part(source: &FormattedText, start: usize, selected: &str) -> Option<(FormattedText, i32)> {
    let before: String = source.text.chars().take(start).collect();
    if !source.text[before.len()..].starts_with(selected) {
        return None;
    }
    let trimmed = selected.trim_start();
    let skipped = &selected[..selected.len() - trimmed.len()];
    let text = trimmed.trim_end().to_owned();
    let start = utf16_len(&before) + utf16_len(skipped);
    let end = start + utf16_len(&text);

    let entities = move_entities(source, |offset| offset.clamp(start, end) - start);
    Some((FormattedText { text, entities }, start))
}

/// The first `max_chars` characters on one line, for labels of a single line. More of them end
/// with "…": a label only adds its own where it has too little room.
pub fn one_line(source: &FormattedText, max_chars: usize) -> FormattedText {
    let mut text = String::new();
    // For each UTF-16 unit of the source, where it is in the line.
    let mut places = Vec::new();
    let (mut place, mut count) = (0, 0);
    for c in source.text.chars() {
        if count == max_chars {
            text.push('…');
            break;
        }
        places.extend(std::iter::repeat_n(place, c.len_utf16()));
        let c = if c.is_whitespace() { ' ' } else { c };
        if c == ' ' && (text.is_empty() || text.ends_with(' ')) {
            continue;
        }
        text.push(c);
        place += c.len_utf16() as i32;
        count += 1;
    }

    let entities = move_entities(source, |offset| {
        let offset = usize::try_from(offset).unwrap_or_default();
        places.get(offset).copied().unwrap_or(place)
    });
    FormattedText { text, entities }
}

/// The start of a text that fills about `lines` lines of `chars` characters. A label can't do
/// it: its `lines` count in every paragraph.
pub fn first_lines(source: &FormattedText, lines: usize, chars: usize) -> FormattedText {
    let shown = start_of_lines(&source.text, lines, chars);
    if shown.len() == source.text.len() {
        return source.clone();
    }
    let end = utf16_len(shown);
    FormattedText {
        text: format!("{shown}…"),
        entities: move_entities(source, |offset| offset.min(end)),
    }
}

fn start_of_lines(text: &str, lines: usize, chars: usize) -> &str {
    let (mut left, mut end) = (lines * chars, 0);
    for line in text.split_inclusive('\n') {
        if left == 0 {
            return text[..end].trim_end();
        }
        let length = line.trim_end().chars().count();
        if length > left {
            let cut = line.char_indices().nth(left - 1);
            return text[..end + cut.map_or(0, |(at, _)| at)].trim_end();
        }
        left -= length.div_ceil(chars).max(1) * chars;
        end += line.len();
    }
    text
}

/// Stands for hidden text in previews, as in Telegram's notifications.
const DOTS: [char; 5] = ['⠡', '⠔', '⢌', '⠢', '⡑'];

/// Dots in place of the parts that are hidden until a click, which stay marked as hidden.
pub fn without_spoilers(source: &FormattedText) -> FormattedText {
    let is_spoiler = |entity: &&TextEntity| entity.r#type == TextEntityType::Spoiler;
    let hidden: Vec<_> = source
        .entities
        .iter()
        .filter(is_spoiler)
        .map(|entity| entity.offset..entity.offset + entity.length)
        .collect();
    if hidden.is_empty() {
        return source.clone();
    }

    let is_hidden = |offset: i32| hidden.iter().any(|range| range.contains(&offset));
    let (mut text, mut offset) = (String::new(), 0);
    for c in source.text.chars() {
        let units = c.len_utf16();
        if is_hidden(offset) && !c.is_whitespace() {
            // As many units as before, so all other formatting keeps its place.
            text.extend((0..units).map(|unit| DOTS[(offset as usize + unit) % DOTS.len()]));
        } else {
            text.push(c);
        }
        offset += units as i32;
    }
    let shown = source.entities.iter();
    let entities = shown
        .filter(|entity| is_spoiler(entity) || !is_hidden(entity.offset))
        .cloned();
    FormattedText {
        text,
        entities: entities.collect(),
    }
}

pub fn join(texts: impl IntoIterator<Item = FormattedText>, separator: &str) -> FormattedText {
    let mut joined = FormattedText::default();
    for text in texts.into_iter().filter(|text| !text.text.is_empty()) {
        if !joined.text.is_empty() {
            joined.text.push_str(separator);
        }
        let start = utf16_len(&joined.text);
        joined.text.push_str(&text.text);
        joined
            .entities
            .extend(move_entities(&text, |offset| offset + start));
    }
    joined
}

/// The text with another one in place of a part of it, which is in UTF-16 units.
pub fn replaced(source: &FormattedText, part: Range<i32>, with: &str) -> FormattedText {
    let (start, end) = (
        byte_at(&source.text, part.start),
        byte_at(&source.text, part.end),
    );
    let text = [
        &source.text[..start as usize],
        with,
        &source.text[end as usize..],
    ]
    .concat();
    let after = part.start + utf16_len(with);
    let entities = move_entities(source, |offset| {
        if offset >= part.end {
            offset - part.end + after
        } else {
            offset.min(part.start)
        }
    });
    FormattedText { text, entities }
}

/// Entities that become empty are dropped.
fn move_entities(source: &FormattedText, place: impl Fn(i32) -> i32) -> Vec<TextEntity> {
    let moved = source.entities.iter().map(|entity| {
        let start = place(entity.offset);
        TextEntity {
            offset: start,
            length: place(entity.offset + entity.length) - start,
            r#type: entity.r#type.clone(),
        }
    });
    moved.filter(|entity| entity.length > 0).collect()
}

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::TextEntityType;

    use super::*;

    /// The emoji is one character and two UTF-16 units.
    const TEXT: &str = "🚉 hello\n\n bold world";

    fn bold(text: &str, offset: i32, length: i32) -> FormattedText {
        FormattedText {
            text: text.to_owned(),
            entities: vec![TextEntity {
                offset,
                length,
                r#type: TextEntityType::Bold,
            }],
        }
    }

    #[test]
    fn a_part_keeps_its_formatting() {
        let source = bold(TEXT, 11, 4);
        let (text, position) = part(&source, 9, " bold w").unwrap_or_default();
        assert_eq!((text, position), (bold("bold w", 0, 4), 11));
        assert_eq!(part(&source, 9, "other"), None);
        let (text, _) = part(&source, 2, "hello").unwrap_or_default();
        assert_eq!(text, plain("hello"));
    }

    #[test]
    fn one_line_moves_the_formatting_with_the_text() {
        let source = bold(TEXT, 11, 4);
        assert_eq!(one_line(&source, 100), bold("🚉 hello bold world", 9, 4));
        assert_eq!(one_line(&source, 10), bold("🚉 hello bo…", 9, 2));
        assert_eq!(one_line(&source, 5), plain("🚉 hel…"));
    }

    #[test]
    fn first_lines_count_through_all_paragraphs() {
        assert_eq!(start_of_lines("one\ntwo", 2, 10), "one\ntwo");
        assert_eq!(start_of_lines("one\n\n\ntwo", 3, 10), "one");
        assert_eq!(
            start_of_lines("a line of 20 letters\ntwo", 2, 10),
            "a line of 20 letters"
        );
        assert_eq!(
            start_of_lines("one\nтакий довгий рядок", 2, 10),
            "one\nтакий дов"
        );
        let source = bold(TEXT, 3, 16);
        assert_eq!(first_lines(&source, 1, 10), bold("🚉 hello…", 3, 5));
    }

    #[test]
    fn previews_show_no_spoilers() {
        let mut source = plain("🚉 my secret 😀, bold");
        for (offset, length, kind) in [
            (3, 12, TextEntityType::Spoiler),
            (3, 2, TextEntityType::Italic),
            (17, 4, TextEntityType::Bold),
        ] {
            source.entities.push(TextEntity {
                offset,
                length,
                r#type: kind,
            });
        }
        let shown = without_spoilers(&source);
        assert_eq!(shown.text.encode_utf16().count(), 21);
        assert!(shown.text.starts_with("🚉 ") && shown.text.ends_with(", bold"));
        assert!(!shown.text.contains("secret") && !shown.text.contains('😀'));
        assert_eq!(shown.entities.len(), 2);
        assert_eq!(shown.entities[0], source.entities[0]);
    }

    #[test]
    fn joined_texts_keep_their_formatting() {
        let texts = [plain("🚉"), plain(""), bold("one", 0, 3)];
        assert_eq!(join(texts, "\n\n"), bold("🚉\n\none", 4, 3));
    }
}
