//! The languages that Telegram translates to.

use gettextrs::gettext;

pub struct Language {
    pub code: &'static str,
    pub name: String,
}

/// By name.
pub fn all() -> Vec<Language> {
    let mut languages: Vec<Language> = table()
        .into_iter()
        .map(|(code, name)| Language { code, name })
        .collect();
    languages.sort_by_cached_key(|language| relm4::gtk::glib::CollationKey::from(&language.name));
    languages
}

pub fn name(code: &str) -> String {
    let known = table().into_iter().find(|(other, _)| *other == code);
    known.map_or_else(|| code.to_owned(), |(_, name)| name)
}

pub fn is_known(code: &str) -> bool {
    table().iter().any(|(other, _)| *other == code)
}

fn table() -> Vec<(&'static str, String)> {
    vec![
        ("af", gettext("Afrikaans")),
        ("sq", gettext("Albanian")),
        ("am", gettext("Amharic")),
        ("ar", gettext("Arabic")),
        ("hy", gettext("Armenian")),
        ("az", gettext("Azerbaijani")),
        ("eu", gettext("Basque")),
        ("be", gettext("Belarusian")),
        ("bn", gettext("Bengali")),
        ("bs", gettext("Bosnian")),
        ("bg", gettext("Bulgarian")),
        ("my", gettext("Myanmar (Burmese)")),
        ("ca", gettext("Catalan")),
        ("ceb", gettext("Cebuano")),
        ("zh-Hans", gettext("Chinese (Simplified)")),
        ("zh-Hant", gettext("Chinese (Traditional)")),
        ("co", gettext("Corsican")),
        ("hr", gettext("Croatian")),
        ("cs", gettext("Czech")),
        ("da", gettext("Danish")),
        ("nl", gettext("Dutch")),
        ("en", gettext("English")),
        ("eo", gettext("Esperanto")),
        ("et", gettext("Estonian")),
        ("fi", gettext("Finnish")),
        ("fr", gettext("French")),
        ("fy", gettext("Frisian")),
        ("gl", gettext("Galician")),
        ("ka", gettext("Georgian")),
        ("de", gettext("German")),
        ("el", gettext("Greek")),
        ("gu", gettext("Gujarati")),
        ("ht", gettext("Haitian Creole")),
        ("ha", gettext("Hausa")),
        ("haw", gettext("Hawaiian")),
        ("he", gettext("Hebrew")),
        ("hi", gettext("Hindi")),
        ("hmn", gettext("Hmong")),
        ("hu", gettext("Hungarian")),
        ("is", gettext("Icelandic")),
        ("ig", gettext("Igbo")),
        ("id", gettext("Indonesian")),
        ("ga", gettext("Irish")),
        ("it", gettext("Italian")),
        ("ja", gettext("Japanese")),
        ("jv", gettext("Javanese")),
        ("kn", gettext("Kannada")),
        ("kk", gettext("Kazakh")),
        ("km", gettext("Khmer")),
        ("rw", gettext("Kinyarwanda")),
        ("ko", gettext("Korean")),
        ("ku", gettext("Kurdish")),
        ("ky", gettext("Kyrgyz")),
        ("lo", gettext("Lao")),
        ("lv", gettext("Latvian")),
        ("lt", gettext("Lithuanian")),
        ("lb", gettext("Luxembourgish")),
        ("mk", gettext("Macedonian")),
        ("mg", gettext("Malagasy")),
        ("ms", gettext("Malay")),
        ("ml", gettext("Malayalam")),
        ("mt", gettext("Maltese")),
        ("mi", gettext("Maori")),
        ("mr", gettext("Marathi")),
        ("mn", gettext("Mongolian")),
        ("ne", gettext("Nepali")),
        ("no", gettext("Norwegian")),
        ("ny", gettext("Nyanja (Chichewa)")),
        ("or", gettext("Odia (Oriya)")),
        ("ps", gettext("Pashto")),
        ("fa", gettext("Persian")),
        ("pl", gettext("Polish")),
        ("pt", gettext("Portuguese")),
        ("pa", gettext("Punjabi")),
        ("ro", gettext("Romanian")),
        ("ru", gettext("Russian")),
        ("sm", gettext("Samoan")),
        ("gd", gettext("Scots Gaelic")),
        ("sr", gettext("Serbian")),
        ("st", gettext("Sesotho")),
        ("sn", gettext("Shona")),
        ("sd", gettext("Sindhi")),
        ("si", gettext("Sinhala (Sinhalese)")),
        ("sk", gettext("Slovak")),
        ("sl", gettext("Slovenian")),
        ("so", gettext("Somali")),
        ("es", gettext("Spanish")),
        ("su", gettext("Sundanese")),
        ("sw", gettext("Swahili")),
        ("sv", gettext("Swedish")),
        ("tl", gettext("Tagalog (Filipino)")),
        ("tg", gettext("Tajik")),
        ("ta", gettext("Tamil")),
        ("tt", gettext("Tatar")),
        ("te", gettext("Telugu")),
        ("th", gettext("Thai")),
        ("tr", gettext("Turkish")),
        ("tk", gettext("Turkmen")),
        ("uk", gettext("Ukrainian")),
        ("ur", gettext("Urdu")),
        ("ug", gettext("Uyghur")),
        ("uz", gettext("Uzbek")),
        ("vi", gettext("Vietnamese")),
        ("cy", gettext("Welsh")),
        ("xh", gettext("Xhosa")),
        ("yi", gettext("Yiddish")),
        ("yo", gettext("Yoruba")),
        ("zu", gettext("Zulu")),
    ]
}
