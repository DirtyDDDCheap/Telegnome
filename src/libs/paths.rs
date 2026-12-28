use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use relm4::gtk::glib;

const STALE_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The account that is shown.
static ACCOUNT: AtomicU32 = AtomicU32::new(0);
static IS_DEMO: AtomicBool = AtomicBool::new(false);
static CACHE_FILES: AtomicU32 = AtomicU32::new(0);

/// From here on nothing of the real accounts is read or changed.
pub fn use_demo() {
    IS_DEMO.store(true, Ordering::Relaxed);
}

pub fn is_demo() -> bool {
    IS_DEMO.load(Ordering::Relaxed)
}

fn name() -> &'static str {
    if is_demo() { "ggram-demo" } else { "ggram" }
}

pub fn set_account(id: u32) {
    ACCOUNT.store(id, Ordering::Relaxed);
}

/// Where an account's TDLib database is. The first account's holds what all of them share too.
pub fn account_directory(id: u32) -> PathBuf {
    let directory = glib::user_data_dir().join(name());
    if id == 0 {
        directory
    } else {
        directory.join("accounts").join(id.to_string())
    }
}

/// A file of the shown account.
pub fn account_file(name: &str) -> PathBuf {
    account_directory(ACCOUNT.load(Ordering::Relaxed)).join(name)
}

/// A file in ggram's data directory, for all accounts.
pub fn data_file(name: &str) -> PathBuf {
    glib::user_data_dir().join(self::name()).join(name)
}

fn cache_directory(name: &str) -> PathBuf {
    glib::user_cache_dir().join(self::name()).join(name)
}

/// A new file name in a private cache directory, for a file about to be sent.
pub fn new_cache_file(directory: &str, extension: &str) -> std::io::Result<PathBuf> {
    // Two threads may ask in the same microsecond.
    let count = CACHE_FILES.fetch_add(1, Ordering::Relaxed);
    let name = format!("{directory}-{}-{count}.{extension}", glib::real_time());
    cache_file(directory, &name)
}

/// A file in a private cache directory, which is there afterwards.
pub fn cache_file(directory: &str, name: &str) -> std::io::Result<PathBuf> {
    let path = cache_directory(directory);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)?;
    Ok(path.join(name))
}

/// Deletes files left behind by a crash or never sent.
pub fn remove_stale_cache_files(directory: &str) {
    let Ok(entries) = std::fs::read_dir(cache_directory(directory)) else {
        return;
    };
    for entry in entries.flatten() {
        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .and_then(|modified| modified.elapsed().map_err(std::io::Error::other))
            .is_ok_and(|age| age > STALE_AFTER);
        if is_stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
