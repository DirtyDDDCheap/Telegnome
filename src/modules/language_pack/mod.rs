//! Interface texts from a language pack of Telegram: an official translation or a custom one.
//!
//! The app's texts are English in the code. `data/telegram-keys.tsv` tells which text of
//! Telegram for macOS says the same. What a pack lacks comes from the catalogs in `po`.
//! The chosen pack lies in a file, because the texts are needed before TDLib is there.

mod plural;
mod wording;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use relm4::gtk::glib;
use serde_json::{Map, Value, json};

use self::plural::{Form, form};
use self::wording::fit;
use super::preferences::Language;
use crate::libs::paths;

pub const FILE: &str = "language.json";

/// The context, the English text, the key and the names of its values. A `#` before the key
/// stands for plural forms. In place of a key there may be a text of its own for texts that
/// the app puts together, like `<Time.at> {time}`, with keys in angle brackets.
const KEYS: &str = include_str!("../../../data/telegram-keys.tsv");

/// The code of a language, its short and its full month names, as glibc has them.
const MONTHS: &str = include_str!("../../../data/months.tsv");

const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const FULL_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "full month name\u{4}May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

static SHOWN: OnceLock<Shown> = OnceLock::new();

struct Shown {
    language: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub id: String,
    /// In the language itself.
    pub name: String,
    /// The language whose plural rules it follows.
    pub language: String,
    /// By the keys of Telegram for macOS; plural forms end in `_one`, `_few` and so on.
    pub strings: HashMap<String, String>,
}

impl Pack {
    fn from_json(text: &str) -> Option<Self> {
        let file: Value = serde_json::from_str(text).ok()?;
        let field = |name: &str| file.get(name)?.as_str().map(str::to_owned);
        let strings = file.get("strings")?.as_object()?;
        Some(Self {
            id: field("id")?,
            name: field("name")?,
            language: field("language")?,
            strings: strings
                .iter()
                .filter_map(|(key, text)| Some((key.clone(), text.as_str()?.to_owned())))
                .collect(),
        })
    }

    fn to_json(&self) -> String {
        let strings: Map<String, Value> = self
            .strings
            .iter()
            .map(|(key, text)| (key.clone(), text.as_str().into()))
            .collect();
        json!({
            "id": self.id,
            "name": self.name,
            "language": self.language,
            "strings": strings,
        })
        .to_string()
    }

    /// The catalog for the texts that Telegram doesn't have.
    pub fn catalog(&self) -> Language {
        if self.language.split(['-', '_']).next() == Some("uk") {
            Language::Ukrainian
        } else {
            Language::English
        }
    }
}

fn path() -> PathBuf {
    paths::data_file(FILE)
}

/// The pack that the next start shows; `None` for a language that comes with the app.
pub fn chosen() -> Option<Pack> {
    Pack::from_json(&std::fs::read_to_string(path()).ok()?)
}

pub fn choose(pack: &Pack) -> Result<(), glib::Error> {
    let path = path();
    if let Some(directory) = path.parent() {
        let _ = std::fs::create_dir_all(directory);
    }
    glib::file_set_contents(path, pack.to_json().as_bytes())
}

pub fn choose_none() {
    let _ = std::fs::remove_file(path());
}

/// The code of the language of the pack that the app shows now.
pub fn shown_language() -> Option<&'static str> {
    SHOWN.get().map(|shown| shown.language.as_str())
}

/// Shows the texts of the pack from now on. Has to run before the first text is asked for.
pub fn show(pack: &Pack) {
    let texts = Texts::new(pack);
    let _ = SHOWN.set(Shown {
        language: pack.language.clone(),
    });
    gettextrs::use_pack(move |context, text, count| texts.find(context, text, count));
}

struct Entry {
    /// With the context before it, like in a compiled catalog.
    text: String,
    key: &'static str,
    is_plural: bool,
    names: Vec<&'static str>,
}

fn entries() -> impl Iterator<Item = Entry> {
    KEYS.lines().filter_map(|line| {
        let mut columns = line.split('\t');
        let (context, text) = (columns.next()?, columns.next()?);
        let (key, names) = (columns.next()?, columns.next()?);
        Some(Entry {
            text: in_context(Some(context), &unescaped(text)),
            key: key.trim_start_matches('#'),
            is_plural: key.starts_with('#'),
            names: names.split_whitespace().collect(),
        })
    })
}

impl Entry {
    fn is_template(&self) -> bool {
        self.key.contains(['<', '{'])
    }

    /// The keys between angle brackets.
    fn parts(&self) -> impl Iterator<Item = &'static str> {
        let parts = self.key.split('<').skip(1);
        parts.filter_map(|part| part.split('>').next())
    }
}

fn unescaped(text: &str) -> String {
    text.replace("\\n", "\n")
}

fn in_context(context: Option<&str>, text: &str) -> String {
    match context {
        Some(context) if !context.is_empty() => format!("{context}\u{4}{text}"),
        _ => text.to_owned(),
    }
}

/// The keys of Telegram that the app has a use for.
pub fn known_keys() -> HashSet<String> {
    let mut keys = HashSet::new();
    for entry in entries() {
        if entry.is_template() {
            keys.extend(entry.parts().map(str::to_owned));
        } else if entry.is_plural {
            keys.extend(Form::ALL.map(|form| format!("{}_{}", entry.key, form.name())));
        } else {
            keys.insert(entry.key.to_owned());
        }
    }
    keys
}

struct Texts {
    language: String,
    plain: HashMap<String, String>,
    /// In the order of `Form::ALL`.
    plural: HashMap<String, [Option<String>; 6]>,
}

impl Texts {
    fn new(pack: &Pack) -> Self {
        let mut texts = Self {
            language: pack.language.clone(),
            plain: months(&pack.language),
            plural: HashMap::new(),
        };
        for entry in entries() {
            let ours = entry.text.rsplit('\u{4}').next().unwrap_or_default();
            let fitted = |key: &str| {
                let theirs = pack.strings.get(key).filter(|text| !text.is_empty())?;
                fit(ours, theirs, &entry.names, &pack.language)
            };
            if entry.is_template() {
                let whole = entry.parts().try_fold(entry.key.to_owned(), |text, key| {
                    Some(text.replace(&format!("<{key}>"), &fitted(key)?))
                });
                if let Some(text) = whole {
                    texts.plain.insert(entry.text, text);
                }
            } else if entry.is_plural {
                let forms = Form::ALL.map(|form| fitted(&format!("{}_{}", entry.key, form.name())));
                if forms.iter().any(Option::is_some) {
                    texts.plural.insert(entry.text, forms);
                }
            } else if let Some(text) = fitted(entry.key) {
                texts.plain.insert(entry.text, text);
            }
        }
        texts
    }

    fn find(&self, context: Option<&str>, text: &str, count: Option<u32>) -> Option<String> {
        let Some(count) = count else {
            return match context {
                Some(_) => self.plain.get(&in_context(context, text)).cloned(),
                None => self.plain.get(text).cloned(),
            };
        };
        let forms = self.plural.get(text)?;
        let of = |form: Form| forms[form as usize].as_ref();
        of(form(&self.language, count))
            .or_else(|| of(Form::Other))
            .or_else(|| of(Form::Many))
            .cloned()
    }
}

/// Telegram's packs have none: its apps take them from the system.
fn months(language: &str) -> HashMap<String, String> {
    let code = language.split(['-', '_']).next().unwrap_or_default();
    let line = MONTHS
        .lines()
        .find_map(|line| line.split_once('\t').filter(|(known, _)| *known == code));
    let Some((short, full)) = line.and_then(|(_, names)| names.split_once('\t')) else {
        return HashMap::new();
    };
    let short = SHORT_MONTHS.iter().zip(short.split(';'));
    let full = FULL_MONTHS.iter().zip(full.split(';'));
    let mut months: HashMap<String, String> = short
        .map(|(english, name)| (english.to_string(), name.to_owned()))
        .collect();
    // They head a calendar.
    months.extend(full.map(|(english, name)| {
        let mut letters = name.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        (english.to_string(), first.chain(letters).collect())
    }));
    months
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(language: &str, strings: &[(&str, &str)]) -> Pack {
        Pack {
            id: language.to_owned(),
            name: "Name".to_owned(),
            language: language.to_owned(),
            strings: strings
                .iter()
                .map(|(key, text)| (key.to_string(), text.to_string()))
                .collect(),
        }
    }

    #[test]
    fn every_line_of_the_table_names_a_text_and_a_key() {
        let mut texts = HashSet::new();
        for entry in entries() {
            assert!(!entry.key.is_empty(), "{:?}", entry.text);
            for name in &entry.names {
                let value = format!("{{{name}}}");
                // The form for one may do without the number.
                let is_there = entry.is_plural || entry.text.contains(&value);
                assert!(is_there, "{:?} {name}", entry.text);
            }
            assert!(texts.insert(entry.text.clone()), "{:?} twice", entry.text);
        }
        assert_eq!(texts.len(), KEYS.lines().count());
    }

    #[test]
    fn every_text_of_the_table_is_in_the_app() {
        let template = include_str!("../../../po/ggram.pot").replace("\"\n\"", "");
        for entry in entries() {
            let text = entry.text.rsplit('\u{4}').next().unwrap();
            let text = text.replace('"', "\\\"").replace('\n', "\\n");
            assert!(
                template.contains(&format!("msgid \"{text}\"\n")),
                "{text:?} is gone: take its line out of data/telegram-keys.tsv"
            );
        }
    }

    #[test]
    fn a_pack_speaks_first_and_has_months() {
        let texts = Texts::new(&pack(
            "de",
            &[("Time.last_seen", "zuletzt gesehen"), ("Time.at", "um")],
        ));
        let find = |text| texts.find(None, text, None);
        assert_eq!(
            find("last seen {when}").as_deref(),
            Some("zuletzt gesehen {when}")
        );
        assert_eq!(find("at {time}").as_deref(), Some("um {time}"));
        assert_eq!(find("{name} is {verb}…").as_deref(), Some("{name} {verb}…"));
        assert_eq!(find("{members}, {online} online"), None);
        assert_eq!(find("Mar").as_deref(), Some("Mär"));
        assert_eq!(find("May").as_deref(), Some("Mai"));
        assert_eq!(
            texts.find(Some("full month name"), "May", None).as_deref(),
            Some("Mai")
        );
        assert_eq!(find("Settings"), None);
    }

    #[test]
    fn a_pack_has_plural_forms() {
        let entry = entries()
            .find(|entry| entry.is_plural && entry.names == ["count"])
            .unwrap();
        let strings = [("one", "%d раз"), ("few", "%d рази"), ("many", "%d разів")]
            .map(|(form, text)| (format!("{}_{form}", entry.key), text));
        let strings = strings.each_ref().map(|(key, text)| (key.as_str(), *text));
        let texts = Texts::new(&pack("uk", &strings));
        for (count, expected) in [
            (21, "{count} раз"),
            (3, "{count} рази"),
            (12, "{count} разів"),
        ] {
            let found = texts.find(None, &entry.text, Some(count)).unwrap();
            assert_eq!(found.to_lowercase(), expected);
        }
    }

    #[test]
    fn a_pack_survives_its_file() {
        let pack = pack("uk", &[("Text.One", "Рядок \"один\"\n2")]);
        assert_eq!(Pack::from_json(&pack.to_json()), Some(pack.clone()));
        assert_eq!(pack.catalog(), Language::Ukrainian);
        assert_eq!(Pack::from_json("{}"), None);
    }
}
