//! Texts of nothing but emoji, which are drawn large. The rule and the sizes are those of
//! Telegram for macOS.

use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::FormattedText;

const JOINER: char = '\u{200d}';
const VARIATION_SELECTOR: char = '\u{fe0f}';
const KEYCAP: char = '\u{20e3}';

/// How many times the size of a text the emoji have; `None` for any other text.
pub fn scale(text: &FormattedText) -> Option<i32> {
    let has_other = |kind: &TextEntityType| !matches!(kind, TextEntityType::CustomEmoji(_));
    if text.entities.iter().any(|entity| has_other(&entity.r#type)) {
        return None;
    }
    let count = count(&text.text)?;
    Some((9 - count.min(9) as i32).max(2))
}

/// The emoji of the text, with the spaces between them.
fn count(text: &str) -> Option<usize> {
    let mut chars = text.trim().chars().peekable();
    let (mut count, mut is_joined, mut has_emoji) = (0, false, false);
    // Two of them are one flag.
    let mut is_half_flag = false;
    while let Some(c) = chars.next() {
        if c == ' ' || c == '\n' {
            count += 1;
            (is_joined, is_half_flag) = (false, false);
            continue;
        }
        match c {
            JOINER => {
                is_joined = true;
                continue;
            }
            VARIATION_SELECTOR | KEYCAP if has_emoji => continue,
            // Skin tones, and the letters of flags such as Scotland's.
            '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}' if has_emoji => continue,
            '\u{1f1e6}'..='\u{1f1ff}' => {
                has_emoji = true;
                is_half_flag = !is_half_flag;
                count += usize::from(is_half_flag);
                continue;
            }
            _ if is_emoji(c) => {}
            _ if may_be_emoji(c) && chars.peek() == Some(&VARIATION_SELECTOR) => {}
            _ => return None,
        }
        has_emoji = true;
        is_half_flag = false;
        if !std::mem::take(&mut is_joined) {
            count += 1;
        }
    }
    has_emoji.then_some(count)
}

/// Looks like an emoji without being asked to (Unicode's Emoji_Presentation).
fn is_emoji(c: char) -> bool {
    matches!(c,
        '\u{231a}'..='\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}'
        | '\u{25fd}'..='\u{25fe}' | '\u{2614}'..='\u{2615}' | '\u{2648}'..='\u{2653}'
        | '\u{267f}' | '\u{2693}' | '\u{26a1}' | '\u{26aa}'..='\u{26ab}'
        | '\u{26bd}'..='\u{26be}' | '\u{26c4}'..='\u{26c5}' | '\u{26ce}' | '\u{26d4}'
        | '\u{26ea}' | '\u{26f2}'..='\u{26f3}' | '\u{26f5}' | '\u{26fa}' | '\u{26fd}'
        | '\u{2705}' | '\u{270a}'..='\u{270b}' | '\u{2728}' | '\u{274c}' | '\u{274e}'
        | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}' | '\u{27b0}'
        | '\u{27bf}' | '\u{2b1b}'..='\u{2b1c}' | '\u{2b50}' | '\u{2b55}'
        | '\u{1f004}' | '\u{1f0cf}' | '\u{1f18e}' | '\u{1f191}'..='\u{1f19a}'
        | '\u{1f201}' | '\u{1f21a}' | '\u{1f22f}' | '\u{1f232}'..='\u{1f236}'
        | '\u{1f238}'..='\u{1f23a}' | '\u{1f250}'..='\u{1f251}' | '\u{1f300}'..='\u{1f64f}'
        | '\u{1f680}'..='\u{1f6ff}' | '\u{1f7e0}'..='\u{1f7eb}' | '\u{1f7f0}'
        | '\u{1f90c}'..='\u{1f9ff}' | '\u{1fa70}'..='\u{1faff}')
}

/// A sign, digit or letter that a variation selector turns into an emoji.
fn may_be_emoji(c: char) -> bool {
    matches!(c, '#' | '*' | '0'..='9' | '©' | '®' | '\u{203c}'..='\u{3299}' | '\u{1f000}'..='\u{1f2ff}')
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::{FormattedText, TextEntity};

    use super::{TextEntityType, scale};

    fn of(text: &str) -> Option<i32> {
        scale(&FormattedText {
            text: text.to_owned(),
            entities: Vec::new(),
        })
    }

    #[test]
    fn fewer_emoji_are_larger() {
        assert_eq!(of("😀"), Some(8));
        assert_eq!(of("😀😀"), Some(7));
        assert_eq!(of("😀 😀"), Some(6));
        assert_eq!(of("😀😀😀😀😀😀😀"), Some(2));
        assert_eq!(of(&"😀".repeat(40)), Some(2));
    }

    #[test]
    fn emoji_of_many_signs_are_one() {
        for one in ["❤️", "👩‍👩‍👧", "👍🏽", "🇺🇦", "1️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "🤷🏻‍♀️", "🏳️‍🌈"]
        {
            assert_eq!(of(one), Some(8), "{one}");
        }
        assert_eq!(of("🇺🇦🇵🇱"), Some(7));
    }

    #[test]
    fn other_texts_stay_as_they_are() {
        for text in ["", " ", "так 😀", "😀!", "12", "❤", "©", "1"] {
            assert_eq!(of(text), None, "{text}");
        }
        let bold = FormattedText {
            text: "😀".to_owned(),
            entities: vec![TextEntity {
                offset: 0,
                length: 2,
                r#type: TextEntityType::Bold,
            }],
        };
        assert_eq!(scale(&bold), None);
    }
}
