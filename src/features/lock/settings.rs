//! The page that sets, changes and removes the passcode.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::{passcode, schedule};
use crate::components::form_page::{FormPage, button, focus, group, group_of, password, say_wrong};

const MINUTE: i32 = 60;
const HOUR: i32 = 60 * MINUTE;
/// Those of Telegram for macOS.
const AUTO_LOCK_TIMES: [i32; 5] = [0, MINUTE, 5 * MINUTE, HOUR, 5 * HOUR];

/// `on_change` hears of a passcode that was set or removed.
pub fn page(on_change: impl Fn() + 'static) -> adw::PreferencesPage {
    let page = Page {
        form: FormPage::default(),
        on_change: Rc::new(on_change),
    };
    if passcode::is_set() {
        page.show_current();
    } else {
        page.show_new(&gettext("Turn Passcode On"));
    }
    page.form.page
}

#[derive(Clone)]
struct Page {
    form: FormPage,
    on_change: Rc<dyn Fn()>,
}

impl Page {
    /// Only who knows the passcode may change it.
    fn show_current(&self) {
        let current = password(&gettext("Enter your current passcode"));
        let next = button(&gettext("Next"));
        let fields = adw::PreferencesGroup::new();
        fields.add(&current);
        self.form.show(vec![fields, group_of(&[&next])]);

        let (page, entry, pressed) = (self.clone(), current.clone(), next.clone());
        let check = move || {
            let (page, entry, button) = (page.clone(), entry.clone(), pressed.clone());
            if !button.is_sensitive() {
                return;
            }
            button.set_sensitive(false);
            relm4::spawn_local(async move {
                let fits = passcode::fits(entry.text().into()).await;
                button.set_sensitive(true);
                if fits {
                    page.show_options();
                } else {
                    entry.set_text("");
                    say_wrong(&entry, &gettext("Invalid passcode"));
                }
            });
        };
        let press = check.clone();
        next.connect_activated(move |_| press());
        current.connect_entry_activated(move |_| check());
        focus(&current);
    }

    fn show_new(&self, action: &str) {
        let new = password(&gettext("Enter a passcode"));
        let again = password(&gettext("Re-enter the passcode"));
        let save = button(action);
        let fields = group(&gettext(
            "Locks the app with Ctrl+L until the passcode is entered. If you forget it, you'll need to log out and log in again.",
        ));
        fields.add(&new);
        fields.add(&again);
        self.form.show(vec![fields, group_of(&[&save])]);

        let (page, typed, repeated, pressed) =
            (self.clone(), new.clone(), again.clone(), save.clone());
        let set = move || {
            if typed.text().is_empty() || !pressed.is_sensitive() {
                return;
            }
            if typed.text() != repeated.text() {
                say_wrong(&repeated, &gettext("Passcodes are different"));
                return;
            }
            pressed.set_sensitive(false);
            let (page, row, button) = (page.clone(), repeated.clone(), pressed.clone());
            relm4::spawn_local(async move {
                match passcode::set(row.text().into()).await {
                    Ok(()) => {
                        schedule();
                        (page.on_change)();
                        page.show_options();
                    }
                    Err(error) => {
                        button.set_sensitive(true);
                        say_wrong(&row, &error);
                    }
                }
            });
        };
        let press = set.clone();
        save.connect_activated(move |_| press());
        again.connect_entry_activated(move |_| set());
        let next = again.clone();
        new.connect_entry_activated(move |_| {
            next.grab_focus();
        });
        focus(&new);
    }

    fn show_options(&self) {
        let labels = AUTO_LOCK_TIMES.map(time_label);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let current = passcode::auto_lock();
        let auto_lock = adw::ComboRow::builder()
            .title(gettext("Auto-Lock"))
            .subtitle(gettext("When nobody uses the window"))
            .model(&gtk::StringList::new(&labels))
            .selected(
                AUTO_LOCK_TIMES
                    .iter()
                    .position(|time| *time == current)
                    .unwrap_or_default() as u32,
            )
            .build();
        auto_lock.connect_selected_notify(|row| {
            let time = AUTO_LOCK_TIMES[row.selected() as usize];
            if let Err(error) = passcode::set_auto_lock(time) {
                row.set_subtitle(&error);
            }
            schedule();
        });
        let options = group(&gettext(
            "Press Ctrl+L to lock the app, or right-click Settings below the chat list",
        ));
        options.add(&auto_lock);

        let change = button(&gettext("Change Passcode"));
        let page = self.clone();
        change.connect_activated(move |_| page.show_new(&gettext("Change Passcode")));
        let off = button(&gettext("Turn Passcode Off"));
        off.add_css_class("destructive-action");
        let page = self.clone();
        off.connect_activated(move |_| {
            passcode::remove();
            schedule();
            (page.on_change)();
            page.show_new(&gettext("Turn Passcode On"));
        });
        self.form.show(vec![options, group_of(&[&change, &off])]);
    }
}

fn time_label(seconds: i32) -> String {
    if seconds == 0 {
        return gettext("Disabled");
    }
    let (count, text) = if seconds < HOUR {
        let count = seconds / MINUTE;
        let text = ngettext(
            "If away for {count} minute",
            "If away for {count} minutes",
            count as u32,
        );
        (count, text)
    } else {
        let count = seconds / HOUR;
        let text = ngettext(
            "If away for {count} hour",
            "If away for {count} hours",
            count as u32,
        );
        (count, text)
    };
    text.replace("{count}", &count.to_string())
}
