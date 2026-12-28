//! Which form of a word goes with a number: the CLDR rules for whole numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Form {
    pub const ALL: [Form; 6] = [
        Form::Zero,
        Form::One,
        Form::Two,
        Form::Few,
        Form::Many,
        Form::Other,
    ];

    /// As at the end of a key in a language pack.
    pub fn name(self) -> &'static str {
        match self {
            Form::Zero => "zero",
            Form::One => "one",
            Form::Two => "two",
            Form::Few => "few",
            Form::Many => "many",
            Form::Other => "other",
        }
    }
}

/// `language` is a code like `uk` or `pt-br`.
pub fn form(language: &str, count: u32) -> Form {
    let (tens, units) = (count % 100, count % 10);
    let is_teen = (11..=19).contains(&tens);
    match language.split(['-', '_']).next().unwrap_or_default() {
        "id" | "in" | "ja" | "jv" | "km" | "ko" | "lo" | "ms" | "my" | "su" | "th" | "to"
        | "vi" | "yo" | "yue" | "zh" => Form::Other,
        "ak" | "am" | "as" | "bn" | "fa" | "ff" | "fr" | "gu" | "guw" | "hi" | "hy" | "kab"
        | "kn" | "ln" | "mg" | "nso" | "pa" | "pt" | "si" | "ti" | "wa" | "zu"
            if count <= 1 =>
        {
            Form::One
        }
        "be" | "bs" | "hr" | "ru" | "sh" | "sr" | "uk" => match units {
            1 if !is_teen => Form::One,
            2..=4 if !is_teen => Form::Few,
            _ if matches!(language.get(..2), Some("be" | "ru" | "uk")) => Form::Many,
            _ => Form::Other,
        },
        "pl" => match units {
            _ if count == 1 => Form::One,
            2..=4 if !is_teen => Form::Few,
            _ => Form::Many,
        },
        "cs" | "sk" => match count {
            1 => Form::One,
            2..=4 => Form::Few,
            _ => Form::Other,
        },
        "sl" => match tens {
            1 => Form::One,
            2 => Form::Two,
            3 | 4 => Form::Few,
            _ => Form::Other,
        },
        "lt" => match units {
            1 if !is_teen => Form::One,
            2..=9 if !is_teen => Form::Few,
            _ => Form::Other,
        },
        "lv" => match units {
            0 => Form::Zero,
            _ if is_teen => Form::Zero,
            1 => Form::One,
            _ => Form::Other,
        },
        "mo" | "ro" => match count {
            1 => Form::One,
            0 => Form::Few,
            _ if (1..=19).contains(&tens) => Form::Few,
            _ => Form::Other,
        },
        "is" | "mk" if units == 1 && tens != 11 => Form::One,
        "is" | "mk" => Form::Other,
        "ar" => match (count, tens) {
            (0, _) => Form::Zero,
            (1, _) => Form::One,
            (2, _) => Form::Two,
            (_, 3..=10) => Form::Few,
            (_, 11..=99) => Form::Many,
            _ => Form::Other,
        },
        "ga" => match count {
            1 => Form::One,
            2 => Form::Two,
            3..=6 => Form::Few,
            7..=10 => Form::Many,
            _ => Form::Other,
        },
        "cy" => match count {
            0 => Form::Zero,
            1 => Form::One,
            2 => Form::Two,
            3 => Form::Few,
            6 => Form::Many,
            _ => Form::Other,
        },
        "mt" => match (count, tens) {
            (1, _) => Form::One,
            (2, _) => Form::Two,
            (0, _) | (_, 3..=10) => Form::Few,
            (_, 11..=19) => Form::Many,
            _ => Form::Other,
        },
        "gd" => match count {
            1 | 11 => Form::One,
            2 | 12 => Form::Two,
            3..=10 | 13..=19 => Form::Few,
            _ => Form::Other,
        },
        "he" | "iw" if count == 2 => Form::Two,
        "fil" | "tl" if !matches!(units, 4 | 6 | 9) => Form::One,
        "fil" | "tl" => Form::Other,
        _ if count == 1 => Form::One,
        _ => Form::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_get_the_form_of_their_language() {
        for (language, count, expected) in [
            ("en", 1, Form::One),
            ("de", 21, Form::Other),
            ("fr", 0, Form::One),
            ("pt-br", 2, Form::Other),
            ("ja", 1, Form::Other),
            ("uk", 1, Form::One),
            ("uk", 21, Form::One),
            ("uk", 11, Form::Many),
            ("uk", 24, Form::Few),
            ("uk", 112, Form::Many),
            ("sr", 5, Form::Other),
            ("pl", 21, Form::Many),
            ("pl", 22, Form::Few),
            ("cs", 5, Form::Other),
            ("lv", 11, Form::Zero),
            ("ar", 103, Form::Few),
            ("ar", 100, Form::Other),
            ("he", 2, Form::Two),
        ] {
            assert_eq!(form(language, count), expected, "{language} {count}");
        }
    }
}
