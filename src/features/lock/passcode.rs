//! What is kept of the passcode: a salted hash, and when the app locks by itself. It keeps
//! people at the unlocked computer out of the chats; the database has a key of its own.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use relm4::gtk::gio;
use relm4::gtk::glib::{self, KeyFile, KeyFileFlags};

use crate::libs::paths::data_file;

const GROUP: &str = "passcode";
const ROUNDS: u32 = 600_000;
const SALT_LENGTH: usize = 16;

type Hash = [u8; 32];

#[derive(Clone, Debug, PartialEq)]
struct Stored {
    salt: Vec<u8>,
    rounds: u32,
    hash: Vec<u8>,
}

impl Stored {
    fn fits(&self, passcode: &str) -> bool {
        let hash = hash_of(passcode, &self.salt, self.rounds);
        // Every byte is looked at, so that the time tells nothing.
        let differing = hash
            .iter()
            .zip(&self.hash)
            .fold(0, |differing, (a, b)| differing | (a ^ b));
        self.hash.len() == hash.len() && differing == 0
    }
}

pub fn is_set() -> bool {
    stored().is_some()
}

pub async fn fits(passcode: String) -> bool {
    let Some(stored) = stored() else {
        return true;
    };
    gio::spawn_blocking(move || stored.fits(&passcode))
        .await
        .unwrap_or_default()
}

pub async fn set(passcode: String) -> Result<(), String> {
    let made = gio::spawn_blocking(move || {
        let mut salt = vec![0; SALT_LENGTH];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut salt)?;
        let hash = hash_of(&passcode, &salt, ROUNDS).to_vec();
        Ok::<_, std::io::Error>(Stored {
            salt,
            rounds: ROUNDS,
            hash,
        })
    });
    let made = made
        .await
        .map_err(|_| String::new())?
        .map_err(|error| error.to_string())?;
    change(|file| {
        file.set_string(GROUP, "salt", &glib::base64_encode(&made.salt));
        file.set_string(GROUP, "hash", &glib::base64_encode(&made.hash));
        file.set_integer(GROUP, "rounds", made.rounds as i32);
    })
}

pub fn remove() {
    if let Err(error) = std::fs::remove_file(path()) {
        eprintln!("Can't remove the passcode: {error}");
    }
}

/// After how many seconds without the user the app locks; 0 for never.
pub fn auto_lock() -> i32 {
    load().integer(GROUP, "auto-lock").unwrap_or_default()
}

pub fn set_auto_lock(seconds: i32) -> Result<(), String> {
    change(|file| file.set_integer(GROUP, "auto-lock", seconds))
}

fn stored() -> Option<Stored> {
    let file = load();
    let bytes = |key| Some(glib::base64_decode(&file.string(GROUP, key).ok()?));
    Some(Stored {
        salt: bytes("salt")?,
        hash: bytes("hash")?,
        rounds: file.integer(GROUP, "rounds").ok()?.try_into().ok()?,
    })
}

fn load() -> KeyFile {
    let file = KeyFile::new();
    let _ = file.load_from_file(path(), KeyFileFlags::NONE);
    file
}

fn change(change: impl FnOnce(&KeyFile)) -> Result<(), String> {
    let file = load();
    change(&file);
    file.save_to_file(path())
        .map_err(|error| error.to_string())?;
    std::fs::set_permissions(path(), std::fs::Permissions::from_mode(0o600))
        .map_err(|error| error.to_string())
}

fn hash_of(passcode: &str, salt: &[u8], rounds: u32) -> Hash {
    pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(passcode.as_bytes(), salt, rounds)
}

fn path() -> PathBuf {
    data_file("passcode.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_passcode_fits() {
        let stored = Stored {
            salt: vec![1, 2, 3],
            rounds: 2,
            hash: hash_of("Пароль 1", &[1, 2, 3], 2).to_vec(),
        };
        assert!(stored.fits("Пароль 1"));
        assert!(!stored.fits("Пароль 2"));
        assert!(!stored.fits(""));
    }

    #[test]
    fn a_damaged_hash_fits_nothing() {
        let stored = Stored {
            salt: Vec::new(),
            rounds: 1,
            hash: Vec::new(),
        };
        assert!(!stored.fits(""));
    }
}
