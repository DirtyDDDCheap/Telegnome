//! What a text typed with the wrong keyboard layout was meant to be, and which key of a shortcut
//! was pressed whatever the layout.

use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

const LATIN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const UKRAINIAN: &str = "йцукенгшщзхїфівапролджєячсмитьбю";

/// The key as another of the user's layouts names it, when this one has no Latin letters:
/// shortcuts belong to the key, not to the letter on it.
pub fn latin(key: gdk::Key, keycode: u32) -> gdk::Key {
    let is_latin = |key: &gdk::Key| key.to_unicode().is_some_and(|c| c.is_ascii());
    let is_foreign = key.to_unicode().is_some_and(char::is_alphabetic) && !is_latin(&key);
    if !is_foreign {
        return key;
    }
    let names = gdk::Display::default().and_then(|display| display.map_keycode(keycode));
    let names = names.into_iter().flatten();
    let found = names
        .filter(|(at, _)| at.level() == 0)
        .map(|(_, name)| name)
        .find(is_latin)
        // Without a Latin layout: the letter that this place has on most keyboards.
        .or_else(|| on_qwerty(keycode));
    match found {
        Some(found) if key.is_upper() => found.to_upper(),
        Some(found) => found,
        None => key,
    }
}

/// The first key and the letters of each row, by the codes that every keyboard on Linux has.
const ROWS: [(u32, &str); 3] = [(24, "qwertyuiop"), (38, "asdfghjkl"), (52, "zxcvbnm")];

fn on_qwerty(keycode: u32) -> Option<gdk::Key> {
    let letter = ROWS.iter().find_map(|(first, letters)| {
        let place = keycode.checked_sub(*first)?;
        letters.chars().nth(place as usize)
    })?;
    gdk::Key::from_name(letter.to_string())
}

/// The lowercase text, and what the same keys type in the other layout.
pub fn variants(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let mut variants = vec![text.clone()];
    for (from, to) in [(LATIN, UKRAINIAN), (UKRAINIAN, LATIN)] {
        let swapped: String = text
            .chars()
            .map(|c| {
                let key = from.chars().position(|other| other == c);
                key.and_then(|key| to.chars().nth(key)).unwrap_or(c)
            })
            .collect();
        if !variants.contains(&swapped) {
            variants.push(swapped);
        }
    }
    variants
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_found_by_its_place() {
        assert_eq!(on_qwerty(54), Some(gdk::Key::c));
        assert_eq!(on_qwerty(55), Some(gdk::Key::v));
        assert_eq!(on_qwerty(38), Some(gdk::Key::a));
        assert_eq!(on_qwerty(36), None);
    }

    #[test]
    fn a_text_in_the_wrong_layout_is_found_both_ways() {
        assert!(variants("Vfvf").contains(&"мама".to_owned()));
        assert!(variants("пщщпду").contains(&"google".to_owned()));
        assert_eq!(variants("123"), ["123"]);
    }
}
