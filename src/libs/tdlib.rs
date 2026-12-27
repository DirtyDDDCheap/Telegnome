use gettextrs::gettext;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};

use relm4::gtk::glib;
use tdlib_rs::enums::{OptionValue, Update};
use tdlib_rs::functions;

/// TDLib treats a mute longer than 366 days as "forever".
pub const MUTE_FOREVER_S: i32 = i32::MAX;
pub const PRIORITY_PREFETCH: i32 = 1;
pub const PRIORITY_USER: i32 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TdError {
    NotFound,
    RateLimited { retry_after_s: u32 },
    Unauthorized,
    Other { code: i32, message: String },
}

impl From<tdlib_rs::types::Error> for TdError {
    fn from(error: tdlib_rs::types::Error) -> Self {
        match error.code {
            404 => TdError::NotFound,
            401 => TdError::Unauthorized,
            429 => TdError::RateLimited {
                retry_after_s: retry_after(&error.message),
            },
            code => TdError::Other {
                code,
                message: error.message,
            },
        }
    }
}

/// "Too Many Requests: retry after 5" → 5.
fn retry_after(message: &str) -> u32 {
    message
        .rsplit("retry after ")
        .next()
        .filter(|rest| *rest != message)
        .and_then(|rest| rest.trim().parse().ok())
        .unwrap_or_default()
}

impl fmt::Display for TdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TdError::NotFound => write!(f, "{}", gettext("Not found")),
            TdError::RateLimited { retry_after_s } => {
                let template = gettext("Too many requests, try again in {seconds} s");
                write!(
                    f,
                    "{}",
                    template.replace("{seconds}", &retry_after_s.to_string())
                )
            }
            TdError::Unauthorized => write!(f, "{}", gettext("Not authorized")),
            TdError::Other { message, .. } => {
                write!(f, "{}", explain(message).unwrap_or_else(|| message.clone()))
            }
        }
    }
}

/// Telegram's errors are names for developers; these are the ones that a user can cause.
fn explain(message: &str) -> Option<String> {
    Some(match message {
        "PASSWORD_HASH_INVALID" => gettext("Invalid password"),
        "CODE_INVALID" | "EMAIL_CODE_INVALID" | "PHONE_CODE_INVALID" => gettext("Invalid code"),
        "CODE_EXPIRED"
        | "EMAIL_HASH_EXPIRED"
        | "PASSWORD_RECOVERY_EXPIRED"
        | "PHONE_CODE_EXPIRED" => gettext("The code has expired"),
        "EMAIL_INVALID" => gettext("Invalid email address"),
        "PHONE_NUMBER_INVALID" => gettext("Invalid phone number"),
        "PASSWORD_TOO_FRESH" | "SESSION_TOO_FRESH" => {
            gettext("This device logged in too recently, try again later")
        }
        _ => return None,
    })
}

pub async fn call<T>(
    request: impl Future<Output = Result<T, tdlib_rs::types::Error>>,
) -> Result<T, TdError> {
    request.await.map_err(TdError::from)
}

pub async fn run<T, E: Into<TdError>>(request: impl Future<Output = Result<T, E>>) {
    if let Err(error) = request.await {
        glib::g_warning!("ggram", "TDLib request failed: {}", error.into());
    }
}

/// A background action: no toast, the failure goes to the log.
pub fn fire<T, E>(request: impl Future<Output = Result<T, E>> + Send + 'static)
where
    T: Send + 'static,
    E: Into<TdError> + Send + 'static,
{
    glib::spawn_future(run(request));
}

async fn option(name: &str) -> Option<OptionValue> {
    call(functions::get_option(name.to_owned(), client_id()))
        .await
        .ok()
}

pub async fn option_bool(name: &str) -> Option<bool> {
    match option(name).await? {
        OptionValue::Boolean(option) => Some(option.value),
        _ => None,
    }
}

pub async fn option_integer(name: &str) -> Option<i64> {
    match option(name).await? {
        OptionValue::Integer(option) => Some(option.value),
        _ => None,
    }
}

pub async fn option_string(name: &str) -> Option<String> {
    match option(name).await? {
        OptionValue::String(option) => Some(option.value),
        _ => None,
    }
}

/// The clients of all accounts.
static CLIENTS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

static CLIENT_ID: AtomicI32 = AtomicI32::new(-1);

pub fn client_id() -> i32 {
    CLIENT_ID.load(Ordering::Relaxed)
}

/// The client whose account is shown: requests go to it.
pub fn set_client(id: i32) {
    CLIENT_ID.store(id, Ordering::Relaxed);
}

/// Creates a TDLib client and sends the first request, which starts its update stream.
pub fn create_client() -> i32 {
    let id = tdlib_rs::create_client();
    known_clients().push(id);
    relm4::spawn(async move {
        let _ = tdlib_rs::functions::set_log_verbosity_level(1, id).await;
    });
    id
}

/// The client is closed.
pub fn forget_client(id: i32) {
    known_clients().retain(|known| *known != id);
}

pub fn clients() -> Vec<i32> {
    known_clients().clone()
}

fn known_clients() -> std::sync::MutexGuard<'static, Vec<i32>> {
    CLIENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `tdlib_rs::receive` on its own thread. It also resolves pending request futures.
/// `on_update` is told whose client an update is from.
pub fn spawn_receiver(on_update: impl Fn(i32, Update) + Send + 'static) {
    std::thread::spawn(move || {
        loop {
            if let Some((update, id)) = tdlib_rs::receive() {
                on_update(id, update);
            }
        }
    });
}
