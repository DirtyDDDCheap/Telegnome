//! Characters that make a face become an emoji once the word ends.

use relm4::gtk::prelude::*;

use super::rich_text::RichText;
use crate::modules::preferences;

/// The faces that Telegram for macOS knows and that aren't also the end of a plain text, as "8)"
/// in a list is.
const FACES: &[(&str, &str)] = &[
    (":)", "🙂"),
    (":-)", "🙂"),
    (":D", "😄"),
    (":-D", "😄"),
    ("=D", "😃"),
    (":')", "😂"),
    (":'-)", "😂"),
    (":*)", "😊"),
    (";)", "😉"),
    (";-)", "😉"),
    ("XD", "😆"),
    ("xD", "😂"),
    ("O:)", "😇"),
    (":P", "😛"),
    (":-P", "😛"),
    (";P", "😜"),
    (";-P", "😜"),
    (":*", "😚"),
    (":-*", "😚"),
    ("B-)", "😎"),
    (":|", "😐"),
    (":-|", "😐"),
    (":(", "🙁"),
    (":-(", "🙁"),
    (":'(", "😢"),
    (":/", "😕"),
    (":-/", "😕"),
    ("D:", "😧"),
    (":O", "😮"),
    (":-O", "😮"),
    (">:(", "😠"),
    (">:-(", "😠"),
    (":$", "😳"),
    (":X", "😷"),
    ("%)", "😵"),
    ("}:)", "😈"),
    ("<3", "❤️"),
    ("</3", "💔"),
];

fn emoji_of(word: &str) -> Option<&'static str> {
    FACES.iter().find(|(face, _)| *face == word).map(|it| it.1)
}

/// The last word of `text`, whatever spaces follow it, and where it starts and ends.
fn last_word(text: &str) -> (&str, i32, i32) {
    let end = text.trim_end();
    let word = end.rsplit(char::is_whitespace).next().unwrap_or_default();
    let to = end.chars().count();
    (word, (to - word.chars().count()) as i32, to as i32)
}

/// Replaces the word that a space at the cursor has just ended. `kept` is where the user undid
/// that: it stays as it is.
pub fn replace_typed(text: &RichText, kept: &mut Option<i32>) {
    let buffer = &text.buffer;
    let cursor = buffer.cursor_position();
    if buffer.char_count() == 0 {
        *kept = None;
    }
    let before = buffer.text(&buffer.start_iter(), &buffer.iter_at_offset(cursor), true);
    let ended = before.chars().next_back().is_some_and(char::is_whitespace);
    let (word, start, end) = last_word(&before);
    if ended && cursor - end == 1 && *kept != Some(start) && replace(text, word, start, end) {
        *kept = Some(start);
    }
}

/// The word that the message ends with.
pub fn replace_last(text: &RichText, kept: Option<i32>) {
    let all = text.get().text;
    let (word, start, end) = last_word(&all);
    if kept != Some(start) {
        replace(text, word, start, end);
    }
}

fn replace(text: &RichText, word: &str, start: i32, end: i32) -> bool {
    let Some(emoji) = emoji_of(word) else {
        return false;
    };
    let buffer = &text.buffer;
    // In code, or in a link, every character counts.
    if !text.styles_at(&buffer.iter_at_offset(start)).is_empty()
        || !preferences::load().replaces_emoticons
    {
        return false;
    }
    let (mut from, mut to) = (buffer.iter_at_offset(start), buffer.iter_at_offset(end));
    buffer.begin_user_action();
    buffer.delete(&mut from, &mut to);
    buffer.insert(&mut from, emoji);
    buffer.end_user_action();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_word_is_a_face() {
        assert_eq!(last_word("добре :) "), (":)", 6, 8));
        assert_eq!(last_word(":)"), (":)", 0, 2));
        assert_eq!(emoji_of(last_word("1:) ").0), None);
        assert_eq!(emoji_of(last_word("http:/ ").0), None);
        assert_eq!(emoji_of(last_word("a <3 ").0), Some("❤️"));
    }
}
