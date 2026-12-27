//! What a text typed with the wrong keyboard layout was meant to be.

const LATIN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const UKRAINIAN: &str = "йцукенгшщзхїфівапролджєячсмитьбю";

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
    fn a_text_in_the_wrong_layout_is_found_both_ways() {
        assert!(variants("Vfvf").contains(&"мама".to_owned()));
        assert!(variants("пщщпду").contains(&"google".to_owned()));
        assert_eq!(variants("123"), ["123"]);
    }
}
