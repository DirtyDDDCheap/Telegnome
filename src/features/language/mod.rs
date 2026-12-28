//! The language of the interface: the ones that come with the app, Telegram's official
//! translations and custom ones.

mod download;
pub mod link;
mod picker;

use gettextrs::gettext;

pub use self::download::{refresh, start_options};
pub use self::picker::present;
use crate::libs::tdlib::TdError;
use crate::modules::language_pack;
use crate::modules::preferences::{self, Language};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    BuiltIn(Language),
    /// The id of a language pack.
    Pack(String),
}

impl Choice {
    /// What the next start shows.
    fn current() -> Self {
        match language_pack::chosen() {
            Some(pack) => Choice::Pack(pack.id),
            None => Choice::BuiltIn(preferences::load().language),
        }
    }
}

pub fn chosen_name() -> String {
    language_pack::chosen().map_or_else(|| preferences::load().language.label(), |pack| pack.name)
}

async fn choose(choice: &Choice, is_official: bool) -> Result<(), TdError> {
    match choice {
        Choice::BuiltIn(language) => {
            let language = *language;
            preferences::update(|preferences| preferences.language = language);
            language_pack::choose_none();
            download::tell_server(None);
        }
        Choice::Pack(id) => {
            let pack = download::pack(id.clone()).await?;
            if !is_official {
                download::keep_in_list(id.clone()).await?;
            }
            language_pack::choose(&pack).map_err(|error| TdError::Other {
                code: 0,
                message: error.message().to_owned(),
            })?;
            download::tell_server(Some(&pack.id));
        }
    }
    Ok(())
}

/// The texts are made once, at the start.
fn restart_text() -> String {
    gettext("Restart to apply")
}
