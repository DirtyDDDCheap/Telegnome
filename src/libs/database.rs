//! Opens the TDLib database of an account, encrypted with a key from the Secret Service.

use std::future::{Future, poll_fn};
use std::path::Path;
use std::task::Poll;

use relm4::gtk::glib;
use tdlib_rs::enums::OptionValue;
use tdlib_rs::functions;

use super::tdlib::TdError;
use super::{keyring, paths};

const UNAUTHORIZED_CODE: i32 = 401;

/// Answers `WaitTdlibParameters` of the client `id`, after setting the options that TDLib only
/// takes before it.
pub async fn open(
    directory: &Path,
    options: Vec<(&'static str, Option<OptionValue>)>,
    id: i32,
) -> Result<(), TdError> {
    for (name, value) in options {
        send_option(name, value, id).await;
    }
    let directory = directory.to_string_lossy().into_owned();
    if paths::is_demo() {
        return Ok(set_parameters(&directory, String::new(), id).await?);
    }
    let stored_key = match keyring::database_key(&directory).await {
        Ok(key) => key,
        Err(error) => {
            glib::g_warning!("ggram", "No Secret Service, database unencrypted: {error}");
            return Ok(set_parameters(&directory, String::new(), id).await?);
        }
    };
    let result = set_parameters(&directory, stored_key.clone().unwrap_or_default(), id).await;
    let error = match (result, stored_key) {
        (Ok(()), Some(_)) => None,
        (Ok(()), None) => encrypt(&directory, id).await,
        (Err(error), Some(_)) if error.code == UNAUTHORIZED_CODE => {
            keyring::delete_database_key(&directory).await;
            functions::destroy(id).await.err()
        }
        (Err(error), _) => Some(error),
    };
    error.map_or(Ok(()), |error| Err(error.into()))
}

/// Doesn't wait for the answer: TDLib holds it back until it has its parameters.
async fn send_option(name: &'static str, value: Option<OptionValue>, id: i32) {
    let warn = move |error: tdlib_rs::types::Error| {
        glib::g_warning!("ggram", "TDLib refuses {name}: {}", error.message);
    };
    let mut request = Box::pin(functions::set_option(name.to_owned(), value, id));
    // The first poll sends it, so that the order is kept.
    match poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await {
        Poll::Ready(result) => result.err().into_iter().for_each(warn),
        Poll::Pending => {
            relm4::spawn(async move { request.await.err().into_iter().for_each(warn) });
        }
    }
}

async fn set_parameters(
    directory: &str,
    key: String,
    id: i32,
) -> Result<(), tdlib_rs::types::Error> {
    functions::set_tdlib_parameters(
        false,
        directory.into(),
        String::new(),
        key,
        true,
        true,
        true,
        false,
        // Baked in at build time from .env; TDLib reports a missing or wrong value as an error toast.
        option_env!("API_ID")
            .and_then(|id| id.parse().ok())
            .unwrap_or_default(),
        option_env!("API_HASH").unwrap_or_default().into(),
        "en".into(),
        "Desktop".into(),
        String::new(),
        env!("CARGO_PKG_VERSION").into(),
        id,
    )
    .await
}

async fn encrypt(directory: &str, id: i32) -> Option<tdlib_rs::types::Error> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
        .ok()?;
    let key = glib::base64_encode(&bytes).to_string();
    if let Err(error) = functions::set_database_encryption_key(key.clone(), id).await {
        return Some(error);
    }
    // The database stays encrypted only while the keyring holds its key.
    if keyring::store_database_key(directory, &key).await.is_err() {
        return functions::set_database_encryption_key(String::new(), id)
            .await
            .err();
    }
    None
}
