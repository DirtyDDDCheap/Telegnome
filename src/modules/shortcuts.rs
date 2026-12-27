//! The window's keyboard shortcuts, which the user can change.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use crate::modules::preferences;

pub struct Shortcut {
    /// Of the action, without "win.".
    pub name: &'static str,
    pub title: fn() -> String,
    pub defaults: &'static [&'static str],
}

/// The keys by the name of their action; empty for none.
pub type Changed = BTreeMap<String, String>;

thread_local! {
    static KNOWN: Cell<Vec<Shortcut>> = const { Cell::new(Vec::new()) };
}

fn with_known<T>(read: impl FnOnce(&[Shortcut]) -> T) -> T {
    let known = KNOWN.take();
    let result = read(&known);
    KNOWN.set(known);
    result
}

/// Sets the keys of all shortcuts, now and after every change.
pub fn install(shortcuts: Vec<Shortcut>) {
    let changed = preferences::load().shortcuts;
    for shortcut in &shortcuts {
        set_keys(shortcut, &changed);
    }
    KNOWN.set(shortcuts);
}

/// The name, the title and the keys of every shortcut.
pub fn all() -> Vec<(&'static str, String, Vec<String>)> {
    let changed = preferences::load().shortcuts;
    with_known(|known| {
        let known = known.iter();
        known
            .map(|it| {
                (
                    it.name,
                    (it.title)(),
                    keys_of(it.name, it.defaults, &changed),
                )
            })
            .collect()
    })
}

pub fn is_changed(name: &str) -> bool {
    preferences::load().shortcuts.contains_key(name)
}

/// The title of the shortcut that has these keys already.
pub fn taken_by(keys: &str, except: &str) -> Option<(&'static str, String)> {
    let wanted = parsed(keys)?;
    let mut all = all().into_iter();
    all.find(|(name, _, keys)| {
        *name != except && keys.iter().any(|other| parsed(other) == Some(wanted))
    })
    .map(|(name, title, _)| (name, title))
}

fn parsed(keys: &str) -> Option<Keys> {
    gtk::accelerator_parse(keys)
}

/// `None` brings back the original keys. Whoever had the new ones loses them.
pub fn change(name: &str, keys: Option<&str>) {
    let former = keys.and_then(|keys| taken_by(keys, name));
    let changed = preferences::update(|preferences| {
        let changed = &mut preferences.shortcuts;
        match keys {
            Some(keys) => {
                if let Some((former, _)) = former {
                    changed.insert(former.to_owned(), String::new());
                }
                changed.insert(name.to_owned(), keys.to_owned());
            }
            None => {
                changed.remove(name);
            }
        }
    });
    apply(&changed.shortcuts);
}

pub fn reset_all() {
    apply(&preferences::update(|preferences| preferences.shortcuts.clear()).shortcuts);
}

fn apply(changed: &Changed) {
    with_known(|known| {
        for shortcut in known {
            set_keys(shortcut, changed);
        }
    });
}

fn set_keys(shortcut: &Shortcut, changed: &Changed) {
    let keys = keys_of(shortcut.name, shortcut.defaults, changed);
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let action = format!("win.{}", shortcut.name);
    relm4::main_application().set_accels_for_action(&action, &keys);
}

type Keys = (gdk::Key, gdk::ModifierType);

/// The shortcuts of all actions, which do nothing until the end.
pub struct Paused(RefCell<Vec<(String, Vec<String>)>>);

pub fn pause() -> Paused {
    let app = relm4::main_application();
    let mut others = Vec::new();
    for action in app.list_action_descriptions() {
        let keys = app.accels_for_action(&action);
        app.set_accels_for_action(&action, &[]);
        let is_known = with_known(|known| {
            let name = action.trim_start_matches("win.");
            known.iter().any(|shortcut| shortcut.name == name)
        });
        if !is_known {
            let keys = keys.iter().map(|keys| keys.to_string()).collect();
            others.push((action.to_string(), keys));
        }
    }
    Paused(RefCell::new(others))
}

impl Paused {
    /// Whether an action that can't be changed has these keys.
    pub fn holds(&self, keys: Keys) -> bool {
        let others = self.0.borrow();
        let mut all = others.iter().flat_map(|(_, keys)| keys);
        all.any(|other| parsed(other) == Some(keys))
    }

    pub fn end(&self) {
        let app = relm4::main_application();
        for (action, keys) in self.0.take() {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            app.set_accels_for_action(&action, &keys);
        }
        apply(&preferences::load().shortcuts);
    }
}

fn keys_of(name: &str, defaults: &[&str], changed: &Changed) -> Vec<String> {
    match changed.get(name) {
        Some(keys) if keys.is_empty() => Vec::new(),
        Some(keys) => vec![keys.clone()],
        None => defaults.iter().map(|&keys| keys.to_owned()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_replaces_all_keys() {
        let defaults = ["<Alt>Left", "<Control>bracketleft"];
        let mut changed = Changed::new();
        assert_eq!(keys_of("back", &defaults, &changed), defaults);
        changed.insert("back".into(), "<Control>b".into());
        assert_eq!(keys_of("back", &defaults, &changed), ["<Control>b"]);
        changed.insert("back".into(), String::new());
        assert!(keys_of("back", &defaults, &changed).is_empty());
    }
}
