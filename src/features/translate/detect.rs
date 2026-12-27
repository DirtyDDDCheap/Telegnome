//! Which language a text is in, found on this computer.

use whatlang::Lang;

/// Shorter texts don't tell.
const MIN_LETTERS: usize = 10;
/// Of a message, for what a chat is written in.
const SAMPLE_LETTERS: usize = 256;
/// Fewer messages say little about a chat.
const MIN_SAMPLES: usize = 5;
const MAX_SAMPLES: usize = 32;

/// The code of the text's language, where it is clear.
pub fn language_of(text: &str) -> Option<&'static str> {
    if text.chars().filter(|c| c.is_alphabetic()).count() < MIN_LETTERS {
        return None;
    }
    by_letters(text).or_else(|| {
        let info = whatlang::detect(text).filter(whatlang::Info::is_reliable)?;
        code(info.lang())
    })
}

/// Ukrainian and Russian by the letters only one of them has: a sentence is too short for the
/// statistics, which take Russian for Bulgarian.
fn by_letters(text: &str) -> Option<&'static str> {
    let text = text.to_lowercase();
    let has = |letters: &str| text.contains(|c| letters.contains(c));
    // Belarusian, Kazakh and others share some of the letters.
    if has("ўәғқңөұүһ") {
        return None;
    }
    match (has("іїєґ"), has("ыэё")) {
        (true, false) => Some("uk"),
        (false, true) => Some("ru"),
        _ => None,
    }
}

/// What most of a chat is written in. The messages together tell more than each alone.
pub fn main_language<'a>(newest_first: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    let samples: Vec<String> = newest_first
        .filter(|text| text.chars().filter(|c| c.is_alphabetic()).count() >= MIN_LETTERS)
        .take(MAX_SAMPLES)
        .map(|text| text.chars().take(SAMPLE_LETTERS).collect())
        .collect();
    if samples.len() < MIN_SAMPLES {
        return None;
    }
    language_of(&samples.join("\n"))
}

/// Regional forms of a language count as one.
pub fn is_same(one: &str, other: &str) -> bool {
    let base = |code: &str| code.split(['-', '_']).next().unwrap_or("").to_lowercase();
    base(one) == base(other)
}

/// Telegram's codes, for the languages it translates.
fn code(lang: Lang) -> Option<&'static str> {
    Some(match lang {
        Lang::Epo => "eo",
        Lang::Eng => "en",
        Lang::Rus => "ru",
        Lang::Cmn => "zh-Hans",
        Lang::Spa => "es",
        Lang::Por => "pt",
        Lang::Ita => "it",
        Lang::Ben => "bn",
        Lang::Fra => "fr",
        Lang::Deu => "de",
        Lang::Ukr => "uk",
        Lang::Kat => "ka",
        Lang::Ara => "ar",
        Lang::Hin => "hi",
        Lang::Jpn => "ja",
        Lang::Heb => "he",
        Lang::Yid => "yi",
        Lang::Pol => "pl",
        Lang::Amh => "am",
        Lang::Jav => "jv",
        Lang::Kor => "ko",
        Lang::Nob => "no",
        Lang::Dan => "da",
        Lang::Swe => "sv",
        Lang::Fin => "fi",
        Lang::Tur => "tr",
        Lang::Nld => "nl",
        Lang::Hun => "hu",
        Lang::Ces => "cs",
        Lang::Ell => "el",
        Lang::Bul => "bg",
        Lang::Bel => "be",
        Lang::Mar => "mr",
        Lang::Kan => "kn",
        Lang::Ron => "ro",
        Lang::Slv => "sl",
        Lang::Hrv => "hr",
        Lang::Srp => "sr",
        Lang::Mkd => "mk",
        Lang::Lit => "lt",
        Lang::Lav => "lv",
        Lang::Est => "et",
        Lang::Tam => "ta",
        Lang::Vie => "vi",
        Lang::Urd => "ur",
        Lang::Tha => "th",
        Lang::Guj => "gu",
        Lang::Uzb => "uz",
        Lang::Pan => "pa",
        Lang::Aze => "az",
        Lang::Ind => "id",
        Lang::Tel => "te",
        Lang::Pes => "fa",
        Lang::Mal => "ml",
        Lang::Ori => "or",
        Lang::Mya => "my",
        Lang::Nep => "ne",
        Lang::Sin => "si",
        Lang::Khm => "km",
        Lang::Tuk => "tk",
        Lang::Zul => "zu",
        Lang::Sna => "sn",
        Lang::Afr => "af",
        Lang::Slk => "sk",
        Lang::Cat => "ca",
        Lang::Tgl => "tl",
        Lang::Hye => "hy",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_languages_of_a_neighbourhood_are_told_apart() {
        let german = "Morgen fahren wir mit dem Zug nach Hamburg und bleiben dort bis Sonntag.";
        assert_eq!(language_of(german), Some("de"));
        let ukrainian = "Завтра ми поїдемо потягом до Львова і залишимося там до неділі.";
        assert_eq!(language_of(ukrainian), Some("uk"));
        let russian = "Завтра мы поедем на поезде во Львов и останемся там до воскресенья.";
        assert_eq!(language_of(russian), Some("ru"));
        let belarusian = "Заўтра мы паедзем цягніком у Львоў і застанемся там да нядзелі.";
        assert_ne!(language_of(belarusian), Some("ru"));
        assert_ne!(language_of(belarusian), Some("uk"));
        assert_eq!(language_of("ok 👍"), None);
    }

    #[test]
    fn short_messages_tell_the_language_together() {
        let german = [
            "Wann kommst du nach Hause?",
            "Ich habe den Schlüssel vergessen",
            "ok",
            "Der Kuchen steht auf dem Tisch",
            "Kannst du noch Milch mitbringen?",
            "Danke, das ist sehr nett von dir",
        ];
        assert_eq!(main_language(german.into_iter()), Some("de"));
        assert_eq!(main_language(german.into_iter().take(5)), None);
    }

    #[test]
    fn a_region_is_not_another_language() {
        assert!(is_same("zh-Hans", "zh-Hant"));
        assert!(is_same("en_AU", "en"));
        assert!(!is_same("uk", "ru"));
    }
}
