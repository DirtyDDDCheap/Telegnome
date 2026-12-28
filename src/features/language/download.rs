//! Language packs from Telegram.

use std::cell::Cell;
use std::collections::HashMap;

use relm4::gtk::glib;
use tdlib_rs::enums::{
    LanguagePackInfo, LanguagePackStringValue, LanguagePackStrings, OptionValue,
};
use tdlib_rs::functions;
use tdlib_rs::types::{self, OptionValueString};

use crate::libs::paths;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::language_pack::{self, Pack, known_keys};

/// The app is worded like Telegram for macOS.
const TARGET: &str = "macos";
const PACK_OPTION: &str = "language_pack_id";
const DATABASE: &str = "languages.sqlite";

fn text(value: &str) -> Option<OptionValue> {
    Some(OptionValue::String(OptionValueString {
        value: value.to_owned(),
    }))
}

/// What TDLib has to know before it opens its database. With the pack's id it fetches what
/// changed in the translation.
pub fn start_options() -> Vec<(&'static str, Option<OptionValue>)> {
    let database = paths::data_file(DATABASE);
    let mut options = vec![
        (
            "language_pack_database_path",
            text(&database.to_string_lossy()),
        ),
        ("localization_target", text(TARGET)),
    ];
    if let Some(pack) = language_pack::chosen() {
        options.push((PACK_OPTION, text(&pack.id)));
    }
    options
}

/// Bots and Telegram's own messages follow the language too.
pub(super) fn tell_server(id: Option<&str>) {
    let value = id.and_then(text);
    relm4::spawn(async move {
        let set = functions::set_option(PACK_OPTION.to_owned(), value, client_id());
        if let Err(error) = call(set).await {
            glib::g_warning!("ggram", "Can't tell Telegram the language: {error}");
        }
    });
}

pub(super) async fn stop_using() -> Result<(), TdError> {
    call(functions::set_option(
        PACK_OPTION.to_owned(),
        None,
        client_id(),
    ))
    .await
}

pub(super) async fn info(id: String) -> Result<types::LanguagePackInfo, TdError> {
    let info = call(functions::get_language_pack_info(id, client_id())).await?;
    let LanguagePackInfo::LanguagePackInfo(info) = info;
    Ok(info)
}

/// Custom packs stand in the list only once they are added.
pub(super) async fn keep_in_list(id: String) -> Result<(), TdError> {
    call(functions::add_custom_server_language_pack(id, client_id())).await
}

/// The texts of a pack that the app needs, on top of those of the language it is based on.
pub(super) async fn pack(id: String) -> Result<Pack, TdError> {
    let info = info(id).await?;
    let mut strings = HashMap::new();
    if !info.base_language_pack_id.is_empty() {
        add_strings(info.base_language_pack_id, &mut strings).await?;
    }
    add_strings(info.id.clone(), &mut strings).await?;
    Ok(Pack {
        id: info.id,
        name: info.native_name,
        language: info.plural_code,
        strings,
    })
}

async fn add_strings(id: String, all: &mut HashMap<String, String>) -> Result<(), TdError> {
    let strings = call(functions::get_language_pack_strings(
        id,
        Vec::new(),
        client_id(),
    ))
    .await?;
    let LanguagePackStrings::LanguagePackStrings(strings) = strings;
    let known = known_keys();
    let found = strings.strings.into_iter().flat_map(flat);
    all.extend(found.filter(|(key, text)| known.contains(key) && !text.is_empty()));
    Ok(())
}

/// A text with plural forms becomes one text for each, as in an exported pack.
fn flat(string: types::LanguagePackString) -> Vec<(String, String)> {
    let key = string.key;
    match string.value {
        Some(LanguagePackStringValue::Ordinary(text)) => vec![(key, text.value)],
        Some(LanguagePackStringValue::Pluralized(forms)) => [
            ("zero", forms.zero_value),
            ("one", forms.one_value),
            ("two", forms.two_value),
            ("few", forms.few_value),
            ("many", forms.many_value),
            ("other", forms.other_value),
        ]
        .map(|(form, text)| (format!("{key}_{form}"), text))
        .into(),
        Some(LanguagePackStringValue::Deleted) | None => Vec::new(),
    }
}

thread_local! {
    static IS_REFRESHING: Cell<bool> = const { Cell::new(false) };
    static IS_ASKED_AGAIN: Cell<bool> = const { Cell::new(false) };
}

/// Takes what changed in the chosen translation for the next start.
pub fn refresh() {
    if IS_REFRESHING.get() {
        IS_ASKED_AGAIN.set(true);
        return;
    }
    let Some(old) = language_pack::chosen() else {
        return;
    };
    IS_REFRESHING.set(true);
    relm4::spawn_local(async move {
        match pack(old.id.clone()).await {
            // Another one may have been chosen in the meantime. An empty answer is no reason
            // to lose the texts.
            Ok(new) if new != old && !new.strings.is_empty() => {
                if language_pack::chosen().is_some_and(|chosen| chosen.id == new.id)
                    && let Err(error) = language_pack::choose(&new)
                {
                    glib::g_warning!("ggram", "Can't save the language: {error}");
                }
            }
            Ok(_) => {}
            Err(error) => glib::g_warning!("ggram", "Can't refresh the language: {error}"),
        }
        IS_REFRESHING.set(false);
        if IS_ASKED_AGAIN.take() {
            refresh();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_forms_become_texts_of_their_own() {
        let forms = types::LanguagePackStringValuePluralized {
            one_value: "%d раз".to_owned(),
            other_value: "%d раза".to_owned(),
            ..Default::default()
        };
        let texts = flat(types::LanguagePackString {
            key: "Times".to_owned(),
            value: Some(LanguagePackStringValue::Pluralized(forms)),
        });
        assert!(texts.contains(&("Times_one".to_owned(), "%d раз".to_owned())));
        assert!(texts.contains(&("Times_other".to_owned(), "%d раза".to_owned())));
        assert_eq!(texts.len(), 6);
    }
}
