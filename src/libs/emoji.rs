//! The standard emoji, from the list GTK ships for its own chooser.

use std::rc::Rc;

use relm4::gtk::{gio, glib};

const DATA: &str = "/org/gtk/libgtk/emoji/en.data";
/// Code points (see `is_tone_place`), the name in English and in the data's language,
/// keywords in both, the group.
const DATA_TYPE: &str = "a(aussasasu)";
/// Joins the parts of the skin tone samples, which are not emoji on their own.
const COMPONENTS: u32 = 2;
/// Glues the parts of one emoji together.
const JOINER: char = '\u{200d}';
/// Forces the picture form of a character that is also a plain symbol.
const PICTURE: char = '\u{fe0f}';

pub const SKIN_TONES: [char; 5] = ['🏻', '🏼', '🏽', '🏾', '🏿'];

/// Telegram leaves out what makes a symbol such as ❤ a picture in its reactions.
pub fn as_picture(emoji: &str) -> String {
    let mut text = String::new();
    let mut codes = emoji.chars().peekable();
    while let Some(code) = codes.next() {
        text.push(code);
        let is_symbol =
            ('\u{2000}'..'\u{3300}').contains(&code) && ![JOINER, PICTURE].contains(&code);
        if is_symbol && codes.peek() != Some(&PICTURE) {
            text.push(PICTURE);
        }
    }
    text
}

#[derive(Debug, PartialEq)]
pub struct Emoji {
    codes: Vec<u32>,
    pub name: String,
    /// The name and the keywords, in lower case.
    search: String,
    pub group: u32,
}

impl Emoji {
    pub fn text(&self) -> String {
        self.with_tone(None)
    }

    pub fn has_tones(&self) -> bool {
        self.codes.iter().any(|code| is_tone_place(*code))
    }

    pub fn with_tone(&self, tone: Option<char>) -> String {
        let mut text = String::new();
        for code in &self.codes {
            match *code {
                code if is_tone_place(code) => text.extend(tone),
                code => text.extend(char::from_u32(code)),
            }
        }
        // One lone symbol, such as ❤.
        if self.codes.len() == 1 && self.codes[0] < 0x1f000 {
            text.push(PICTURE);
        }
        text
    }

    /// Every word of the query starts some word of the emoji.
    pub fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            self.search
                .split_whitespace()
                .any(|own| own.starts_with(word))
        })
    }
}

/// Newer GTK marks the place of a skin tone with the lightest one, older with 0.
fn is_tone_place(code: u32) -> bool {
    code == 0 || code == u32::from(SKIN_TONES[0])
}

thread_local! {
    static ALL: Rc<Vec<Emoji>> = Rc::new(read().unwrap_or_default());
}

/// Read on the first call.
pub fn all() -> Rc<Vec<Emoji>> {
    ALL.with(Rc::clone)
}

fn read() -> Option<Vec<Emoji>> {
    let bytes = gio::resources_lookup_data(DATA, gio::ResourceLookupFlags::NONE).ok()?;
    let data_type = glib::VariantTy::new(DATA_TYPE).ok()?;
    let data = glib::Variant::from_bytes_with_type(&bytes, data_type);
    let emoji = data.iter().filter_map(|entry| {
        let (codes, _, name, _, keywords, group) =
            entry.get::<(Vec<u32>, String, String, Vec<String>, Vec<String>, u32)>()?;
        let search = format!("{name} {}", keywords.join(" ")).to_lowercase();
        (group != COMPONENTS).then_some(Emoji {
            codes,
            name,
            search,
            group,
        })
    });
    Some(emoji.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_become_pictures() {
        assert_eq!(as_picture("\u{2764}"), "\u{2764}\u{fe0f}");
        assert_eq!(as_picture("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
        assert_eq!(
            as_picture("\u{2764}\u{200d}\u{1f525}"),
            "\u{2764}\u{fe0f}\u{200d}\u{1f525}"
        );
        assert_eq!(as_picture("🔥"), "🔥");
    }

    #[test]
    fn tones_and_search() {
        let wave = |place| Emoji {
            codes: vec![0x1f44b, place],
            name: "waving hand".into(),
            search: "waving hand hello bye".into(),
            group: 1,
        };
        for wave in [wave(0), wave(0x1f3fb)] {
            assert!(wave.has_tones());
            assert_eq!(wave.text(), "👋");
            assert_eq!(wave.with_tone(Some(SKIN_TONES[4])), "👋🏿");
        }
        let wave = wave(0);
        assert!(wave.matches("hand wav"));
        assert!(!wave.matches("aving"));
    }
}
