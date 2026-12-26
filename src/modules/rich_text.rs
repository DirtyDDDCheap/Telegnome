//! Cutting and joining Telegram's formatted texts, whose entities count UTF-16 units.

use tdlib_rs::types::{FormattedText, TextEntity};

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

/// The first `max_chars` characters on one line, for labels of a single line.
pub fn one_line(source: &FormattedText, max_chars: usize) -> FormattedText {
    let mut text = String::new();
    // For each UTF-16 unit of the source, where it is in the line.
    let mut places = Vec::new();
    let (mut place, mut count) = (0, 0);
    for c in source.text.chars() {
        if count == max_chars {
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
        assert_eq!(one_line(&source, 10), bold("🚉 hello bo", 9, 2));
        assert_eq!(one_line(&source, 5), plain("🚉 hel"));
    }

    #[test]
    fn joined_texts_keep_their_formatting() {
        let texts = [plain("🚉"), plain(""), bold("one", 0, 3)];
        assert_eq!(join(texts, "\n\n"), bold("🚉\n\none", 4, 3));
    }
}
