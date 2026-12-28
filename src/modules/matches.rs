//! Where the words of a search stand in a text.

use std::ops::Range;

/// Shorter queries count only at the start of a word, where Telegram looks for them: "a" is in
/// nearly every one.
const MIN_INSIDE: usize = 3;

/// The bytes of every place where `query` stands, whatever its case; where it doesn't as a
/// whole, those of its words.
pub fn find(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = query.trim();
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let text = Folded::of(text);
    let whole = text.places_of(query);
    if !whole.is_empty() {
        return whole;
    }
    let mut found: Vec<_> = query
        .split_whitespace()
        .flat_map(|word| text.places_of(word))
        .collect();
    found.sort_unstable_by_key(|range| (range.start, range.end));
    found
}

/// A text in lower case, each letter with the bytes of the original that it stands for.
struct Folded(Vec<(char, Range<usize>)>);

impl Folded {
    fn of(text: &str) -> Self {
        let letters = text.char_indices().flat_map(|(at, letter)| {
            let bytes = at..at + letter.len_utf8();
            letter
                .to_lowercase()
                .map(move |lower| (lower, bytes.clone()))
        });
        Self(letters.collect())
    }

    fn places_of(&self, word: &str) -> Vec<Range<usize>> {
        let word: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
        let Some(&first) = word.first() else {
            return Vec::new();
        };
        // Writing without spaces between the words has no upper case either.
        let is_anywhere = word.len() >= MIN_INSIDE || !(first.is_lowercase() || first.is_numeric());
        let mut found = Vec::new();
        let mut at = 0;
        while at + word.len() <= self.0.len() {
            let part = &self.0[at..at + word.len()];
            let is_start = at == 0 || !self.0[at - 1].0.is_alphanumeric();
            if (is_anywhere || is_start) && part.iter().map(|it| it.0).eq(word.iter().copied()) {
                found.push(part[0].1.start..part[word.len() - 1].1.end);
                at += word.len();
            } else {
                at += 1;
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, query: &str) -> Vec<&'a str> {
        find(text, query)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn finds_every_place_in_any_case() {
        assert_eq!(
            found("YouTube і youtube.com", " youtube "),
            ["YouTube", "youtube"]
        );
        assert_eq!(found("Єрмак, єрмака", "ЄРМАК"), ["Єрмак", "єрмак"]);
        assert_eq!(found("нічого", "щось"), [""; 0]);
        assert_eq!(found("нічого", "  "), [""; 0]);
    }

    #[test]
    fn a_phrase_goes_before_its_words() {
        assert_eq!(
            found("new york, york new york", "New York"),
            ["new york", "new york"]
        );
        assert_eq!(found("york is new", "new york"), ["york", "new"]);
    }

    #[test]
    fn short_words_count_at_the_start_only() {
        assert_eq!(found("на Банані", "на"), ["на"]);
        assert_eq!(found("我爱你们", "爱你"), ["爱你"]);
    }
}
