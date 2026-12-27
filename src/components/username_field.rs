//! An entry for a public name, which asks Telegram whether the name is free.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::CheckChatUsernameResult;
use tdlib_rs::functions;

use crate::libs::tdlib::{TdError, call, client_id};

/// No request for each typed letter.
const CHECK_DELAY: Duration = Duration::from_millis(500);
const NAME_MAX: i32 = 32;

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Unchanged,
    Pending,
    Free,
    Refused,
}

pub struct UsernameField {
    pub row: adw::EntryRow,
    /// What Telegram says about the name; belongs right below the row.
    pub status: gtk::Label,
    /// The chat, or the user, that gets the name.
    chat_id: i64,
    saved: RefCell<String>,
    check: Cell<Check>,
    /// Bumped by every change: late answers are dropped.
    generation: Cell<u64>,
}

impl UsernameField {
    pub fn new(chat_id: i64, saved: &str) -> Rc<Self> {
        let row = adw::EntryRow::builder()
            .title(gettext("Username"))
            .max_length(NAME_MAX)
            .text(saved)
            .build();
        row.add_prefix(&gtk::Label::new(Some("@")));
        Rc::new(Self {
            row,
            status: gtk::Label::builder()
                .css_classes(["caption"])
                .xalign(0.0)
                .wrap(true)
                .margin_top(6)
                .margin_start(12)
                .visible(false)
                .build(),
            chat_id,
            saved: RefCell::new(saved.to_owned()),
            check: Cell::new(Check::Unchanged),
            generation: Cell::default(),
        })
    }

    pub fn text(&self) -> String {
        self.row.text().trim().trim_start_matches('@').to_owned()
    }

    pub fn set_saved(&self, name: String) {
        self.saved.replace(name);
    }

    pub fn is_ok(&self) -> bool {
        matches!(self.check.get(), Check::Unchanged | Check::Free)
    }

    /// `on_change` runs when the name or the answer about it changes.
    pub fn connect_changed(self: &Rc<Self>, on_change: impl Fn() + 'static) {
        let on_change = Rc::new(on_change);
        let field = Rc::downgrade(self);
        self.row.connect_changed(move |_| {
            if let Some(field) = field.upgrade() {
                field.ask(on_change.clone());
                on_change();
            }
        });
    }

    fn ask(self: &Rc<Self>, on_answer: Rc<impl Fn() + 'static>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let name = self.text();
        // An empty one takes the username away.
        if name.is_empty() || name == *self.saved.borrow() {
            self.show(Check::Unchanged, "");
            return;
        }

        self.show(Check::Pending, "");
        let field = self.clone();
        relm4::spawn_local(async move {
            glib::timeout_future(CHECK_DELAY).await;
            if field.generation.get() != generation {
                return;
            }
            let request = functions::check_chat_username(field.chat_id, name.clone(), client_id());
            let result = call(request).await;
            if field.generation.get() != generation {
                return;
            }
            let (check, text) = verdict(&name, result);
            field.show(check, &text);
            on_answer();
        });
    }

    fn show(&self, check: Check, text: &str) {
        self.check.set(check);
        self.status.set_label(text);
        self.status.set_visible(!text.is_empty());
        let color = if check == Check::Free {
            "success"
        } else {
            "error"
        };
        self.status.set_css_classes(&["caption", color]);
    }
}

fn verdict(name: &str, result: Result<CheckChatUsernameResult, TdError>) -> (Check, String) {
    let text = match result {
        Ok(CheckChatUsernameResult::Ok) => {
            let text = gettext("{name} is available").replace("{name}", &format!("@{name}"));
            return (Check::Free, text);
        }
        Ok(CheckChatUsernameResult::UsernameInvalid) => {
            gettext("This username is invalid. Use at least 5 letters a–z, digits and underscores.")
        }
        Ok(
            CheckChatUsernameResult::UsernameOccupied
            | CheckChatUsernameResult::UsernamePurchasable,
        ) => gettext("This username is already taken."),
        Ok(CheckChatUsernameResult::PublicChatsTooMany) => {
            gettext("You have too many public groups and channels.")
        }
        Ok(CheckChatUsernameResult::PublicGroupsUnavailable) => {
            gettext("You can't have public groups.")
        }
        Err(error) => error.to_string(),
    };
    (Check::Refused, text)
}
