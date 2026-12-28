//! The demo: Telegnome with a made-up account (the `demo` package), for showing the app and for
//! trying things out. It is a process of its own with folders of its own, so that nothing of
//! it can get to the real accounts; the app replaces itself to go there and back.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use relm4::gtk::glib;

use crate::libs::paths;
use crate::modules::language_pack;

const VARIABLE: &str = "TELEGNOME_DEMO";
const PREFERENCES: &str = "preferences.ini";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Account {
    Real,
    Demo,
    /// With as many chats as an old account has.
    BigDemo,
}

impl Account {
    fn from_variable(value: Option<&str>) -> Self {
        match value {
            Some("big") => Self::BigDemo,
            Some("1") => Self::Demo,
            _ => Self::Real,
        }
    }

    fn variable(self) -> Option<&'static str> {
        match self {
            Self::Real => None,
            Self::Demo => Some("1"),
            Self::BigDemo => Some("big"),
        }
    }
}

/// What the app opens again with once it has quit.
static NEXT: Mutex<Option<Account>> = Mutex::new(None);

/// Has to run before anything of an account is read.
pub fn start_if_chosen() {
    let account = Account::from_variable(std::env::var(VARIABLE).ok().as_deref());
    if account == Account::Real {
        return;
    }
    let look = [PREFERENCES, language_pack::FILE].map(|name| (name, paths::data_file(name)));
    paths::use_demo();
    let directory = paths::account_directory(0);
    let options = demo::Options {
        directory: directory.clone(),
        is_big: account == Account::BigDemo,
    };
    if let Err(error) = demo::start(options) {
        // Without the demo behind it, TDLib would get the requests.
        eprintln!("Can't prepare the demo in {}: {error}", directory.display());
        std::process::exit(1);
    }
    // It looks as the user has it.
    for (name, path) in look {
        let copy = paths::data_file(name);
        if std::fs::copy(path, &copy).is_err() {
            let _ = std::fs::remove_file(copy);
        }
    }
}

/// The app has to quit after this.
pub fn open_next(account: Account) {
    *NEXT.lock().unwrap_or_else(|error| error.into_inner()) = Some(account);
}

/// Replaces the app, which has quit, if another account was asked for.
pub fn go_on() {
    let next = NEXT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    let Some(account) = next else {
        return;
    };
    // An update may have replaced the file that runs, so its name is what counts.
    let program = std::env::args_os().next().map(PathBuf::from);
    let program = program
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::current_exe().ok());
    let Some(program) = program else {
        return;
    };
    let mut command = Command::new(program);
    match account.variable() {
        Some(value) => command.env(VARIABLE, value),
        None => command.env_remove(VARIABLE),
    };
    let error = command.exec();
    glib::g_warning!("ggram", "Can't open the app again: {error}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_survive_the_way_through_the_environment() {
        for account in [Account::Real, Account::Demo, Account::BigDemo] {
            assert_eq!(Account::from_variable(account.variable()), account);
        }
        assert_eq!(Account::from_variable(Some("nonsense")), Account::Real);
    }
}
