//! Two-Step Verification: the password that a new login asks for besides the code.

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{self, ResetPasswordResult};
use tdlib_rs::functions;
use tdlib_rs::types::{EmailAddressAuthenticationCodeInfo, Error, PasswordState};

use super::Context;
use crate::components::form_page::{
    FormPage, button, entry, focus, group, group_of, password, say_wrong,
};
use crate::components::widgets::confirm;
use crate::features::settings::section_page;
use crate::libs::format::format_last_seen;
use crate::libs::tdlib::{TdError, call, client_id};

pub async fn is_on() -> Result<bool, TdError> {
    load().await.map(|state| state.has_password)
}

pub fn open(context: &Context, on_change: impl Fn(bool) + 'static) {
    let page = Page {
        context: context.clone(),
        form: FormPage::default(),
        is_busy: Rc::default(),
        on_change: Rc::new(on_change),
    };
    let title = gettext("Two-Step Verification");
    context
        .navigation
        .push(&section_page(&title, &page.form.page));
    page.reload();
}

/// What a password protects against losing it.
#[derive(Clone)]
struct Known {
    password: String,
    has_email: bool,
}

#[derive(Clone)]
struct Page {
    context: Context,
    form: FormPage,
    /// One request at a time: a second press would send a code twice.
    is_busy: Rc<Cell<bool>>,
    on_change: Rc<dyn Fn(bool)>,
}

impl Page {
    fn reload(&self) {
        let page = self.clone();
        self.request(load(), None, move |state| page.show(&state));
    }

    fn show(&self, state: &PasswordState) {
        (self.on_change)(state.has_password);
        match &state.recovery_email_address_code_info {
            Some(info) => self.show_email_code(info),
            None if state.has_password => self.show_gate(state),
            None => self.show_setup(None),
        }
    }

    /// Sends a request; its error shows on `row`, or as a toast without one.
    fn request<T: 'static>(
        &self,
        request: impl Future<Output = Result<T, TdError>> + 'static,
        row: Option<&adw::EntryRow>,
        on_done: impl FnOnce(T) + 'static,
    ) {
        if self.is_busy.replace(true) {
            return;
        }
        let (page, row) = (self.clone(), row.cloned());
        relm4::spawn_local(async move {
            let result = request.await;
            page.is_busy.set(false);
            match (result, row) {
                (Ok(answer), _) => on_done(answer),
                (Err(error), Some(row)) => say_wrong(&row, &error.to_string()),
                (Err(error), None) => page.context.toast_error(&error),
            }
        });
    }

    /// Whoever wants to change something has to know the password.
    fn show_gate(&self, state: &PasswordState) {
        let current = password(&gettext("Enter your password"));
        let next = button(&gettext("Next"));
        let forgot = button(&gettext("Forgot Password?"));
        let mut description = gettext(
            "Your account is protected with an additional password, which a new login asks for",
        );
        if !state.password_hint.is_empty() {
            let hint = gettext("Hint: {hint}").replace("{hint}", &state.password_hint);
            description = format!("{description}\n\n{hint}");
        }
        let fields = group(&gtk::glib::markup_escape_text(&description));
        fields.add(&current);
        let has_email = state.has_recovery_email_address;
        let actions = if state.pending_reset_date > 0 {
            self.reset_group(state.pending_reset_date)
        } else {
            group_of(&[&forgot])
        };
        self.form.show(vec![fields, group_of(&[&next]), actions]);

        let (page, row) = (self.clone(), current.clone());
        let check = move || {
            let typed = row.text().to_string();
            if typed.is_empty() {
                return;
            }
            let known = Known {
                password: typed.clone(),
                has_email,
            };
            let shown = page.clone();
            // The only request that takes the password and changes nothing.
            let request = call(functions::get_recovery_email_address(typed, client_id()));
            page.request(request, Some(row.upcast_ref()), move |_| {
                shown.show_options(known);
            });
        };
        let press = check.clone();
        next.connect_activated(move |_| press());
        current.connect_entry_activated(move |_| check());
        let page = self.clone();
        forgot.connect_activated(move |row| page.recover(row, has_email));
        focus(&current);
    }

    fn show_options(&self, known: Known) {
        let change = button(&gettext("Change Password"));
        let (page, current) = (self.clone(), known.clone());
        change.connect_activated(move |_| page.show_setup(Some(current.clone())));

        let email = button(&if known.has_email {
            gettext("Change Recovery Email")
        } else {
            gettext("Set Recovery Email")
        });
        let (page, current) = (self.clone(), known.clone());
        email.connect_activated(move |_| page.show_email(current.clone()));

        let disable = button(&gettext("Disable Password"));
        disable.add_css_class("destructive-action");
        let page = self.clone();
        disable.connect_activated(move |row| {
            let (page, current) = (page.clone(), known.password.clone());
            confirm(
                row,
                &gettext("Disable Password?"),
                &gettext("A code will be enough to log in to your account"),
                &gettext("_Disable"),
                move || {
                    let request = set_password(current.clone(), "", "", None);
                    let shown = page.clone();
                    page.request(request, None, move |state| shown.show(&state));
                },
            );
        });

        let options = group(&gettext(
            "You'll need the password you set up here to log in to your Telegram account",
        ));
        options.add(&change);
        options.add(&email);
        self.form.show(vec![options, group_of(&[&disable])]);
    }

    /// `known` is the password to replace; without one the recovery email is asked for too.
    fn show_setup(&self, known: Option<Known>) {
        let is_new = known.is_none();
        let new = password(&gettext("Enter a password"));
        let again = password(&gettext("Re-enter the password"));
        let hint = entry(&gettext("Hint (optional)"));
        let email = entry(&gettext("Recovery email"));
        email.set_input_purpose(gtk::InputPurpose::Email);
        let save = button(&if is_new {
            gettext("Set Additional Password")
        } else {
            gettext("Change Password")
        });

        let fields = group(&gettext(
            "You can set a password that will be required when you log in on a new device in addition to the code",
        ));
        fields.add(&new);
        fields.add(&again);
        fields.add(&hint);
        let mut groups = vec![fields];
        if is_new {
            let recovery = group(&gettext(
                "The email is the only way to recover a forgotten password",
            ));
            recovery.add(&email);
            groups.push(recovery);
        }
        groups.push(group_of(&[&save]));
        self.form.show(groups);

        let current = known.map(|known| known.password).unwrap_or_default();
        let page = self.clone();
        let (typed, repeated) = (new.clone(), again.clone());
        save.connect_activated(move |button| {
            if typed.text().is_empty() {
                typed.grab_focus();
                return;
            }
            if typed.text() != repeated.text() {
                say_wrong(&repeated, &gettext("The passwords don't match"));
                return;
            }
            let address = email.text().trim().to_owned();
            let (sent, row, current) = (page.clone(), email.clone(), current.clone());
            let (new, hint) = (typed.text().to_string(), hint.text().to_string());
            let has_email = !address.is_empty();
            let save = move || {
                let request = set_password(
                    current.clone(),
                    &new,
                    &hint,
                    has_email.then(|| address.clone()),
                );
                let shown = sent.clone();
                let row = has_email.then_some(&row);
                sent.request(request, row, move |state| shown.show(&state));
            };
            if is_new && !has_email {
                confirm(
                    button,
                    &gettext("No Recovery Email?"),
                    &gettext(
                        "If you forget your password, you will lose access to your Telegram account. There will be no way to restore it.",
                    ),
                    &gettext("_Skip"),
                    save,
                );
            } else {
                save();
            }
        });
        let next = again.clone();
        new.connect_entry_activated(move |_| {
            next.grab_focus();
        });
        focus(&new);
    }

    fn show_email(&self, known: Known) {
        let email = entry(&gettext("Recovery email"));
        email.set_input_purpose(gtk::InputPurpose::Email);
        let save = button(&gettext("Next"));
        let fields = group(&gettext(
            "The email is the only way to recover a forgotten password",
        ));
        fields.add(&email);
        self.form.show(vec![fields, group_of(&[&save])]);

        let (page, row) = (self.clone(), email.clone());
        let send = move || {
            let address = row.text().trim().to_owned();
            if address.is_empty() {
                return;
            }
            let request =
                functions::set_recovery_email_address(known.password.clone(), address, client_id());
            let shown = page.clone();
            page.request(state_of(request), Some(&row), move |state| {
                shown.show(&state);
            });
        };
        let press = send.clone();
        save.connect_activated(move |_| press());
        email.connect_entry_activated(move |_| send());
        focus(&email);
    }

    /// The email counts once the code that was sent there is typed.
    fn show_email_code(&self, info: &EmailAddressAuthenticationCodeInfo) {
        let resend = button(&gettext("Resend Code"));
        let cancel = button(&gettext("Cancel Email Setup"));
        cancel.add_css_class("destructive-action");
        let page = self.clone();
        resend.connect_activated(move |_| {
            let request = functions::resend_recovery_email_address_code(client_id());
            let shown = page.clone();
            page.request(state_of(request), None, move |state| shown.show(&state));
        });
        let page = self.clone();
        cancel.connect_activated(move |_| {
            let request = functions::cancel_recovery_email_address_verification(client_id());
            let shown = page.clone();
            page.request(state_of(request), None, move |state| shown.show(&state));
        });
        let page = self.clone();
        self.show_code(info, &[&resend, &cancel], move |code, row| {
            let request = functions::check_recovery_email_address_code(code, client_id());
            let shown = page.clone();
            page.request(state_of(request), Some(row), move |state| {
                shown.show(&state);
            });
        });
    }

    fn show_code(
        &self,
        info: &EmailAddressAuthenticationCodeInfo,
        actions: &[&adw::ButtonRow],
        on_code: impl Fn(String, &adw::EntryRow) + 'static,
    ) {
        let code = entry(&gettext("Code"));
        code.set_input_purpose(gtk::InputPurpose::Digits);
        let next = button(&gettext("Next"));
        let text = gettext("Please enter the code we've just emailed to {email}")
            .replace("{email}", &info.email_address_pattern);
        let fields = group(&gtk::glib::markup_escape_text(&text));
        fields.add(&code);
        let mut groups = vec![fields, group_of(&[&next])];
        if !actions.is_empty() {
            groups.push(group_of(actions));
        }
        self.form.show(groups);

        let on_code = Rc::new(on_code);
        let (row, send) = (code.clone(), on_code.clone());
        next.connect_activated(move |_| send(row.text().trim().to_owned(), &row));
        code.connect_entry_activated(move |row| on_code(row.text().trim().to_owned(), row));
        focus(&code);
    }

    fn recover(&self, row: &adw::ButtonRow, has_email: bool) {
        if !has_email {
            self.ask_to_reset(row);
            return;
        }
        let page = self.clone();
        let request = call(functions::request_password_recovery(client_id()));
        self.request(request, None, move |info| {
            let enums::EmailAddressAuthenticationCodeInfo::EmailAddressAuthenticationCodeInfo(info) =
                info;
            let no_access = button(&gettext("No Access to the Email?"));
            let asked = page.clone();
            no_access.connect_activated(move |row| asked.ask_to_reset(row));
            let recovering = page.clone();
            page.show_code(&info, &[&no_access], move |code, row| {
                // Without a new password this removes the forgotten one.
                let request =
                    functions::recover_password(code, String::new(), String::new(), client_id());
                let shown = recovering.clone();
                recovering.request(state_of(request), Some(row), move |state| {
                    shown.show(&state);
                });
            });
        });
    }

    fn ask_to_reset(&self, row: &adw::ButtonRow) {
        let page = self.clone();
        confirm(
            row,
            &gettext("Reset Password?"),
            &gettext(
                "Without the recovery email you can either remember your password or wait 7 days until it is reset",
            ),
            &gettext("_Reset"),
            move || page.reset(),
        );
    }

    fn reset(&self) {
        let page = self.clone();
        let request = call(functions::reset_password(client_id()));
        self.request(request, None, move |result| {
            if let ResetPasswordResult::Declined(declined) = result {
                let text = gettext("Unable to reset the password, try again {time}")
                    .replace("{time}", &format_last_seen(declined.retry_date));
                page.context.toast.emit(super::SettingsMsg::Toast(text));
            }
            page.reload();
        });
    }

    fn reset_group(&self, date: i32) -> adw::PreferencesGroup {
        let now = gtk::glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
        let left = i64::from(date) - now;
        if left <= 0 {
            let reset = button(&gettext("Reset Password"));
            reset.add_css_class("destructive-action");
            let page = self.clone();
            reset.connect_activated(move |_| page.reset());
            return group_of(&[&reset]);
        }
        let waiting = group(
            &gettext("You can reset your password in {time}.").replace("{time}", &wait_label(left)),
        );
        let cancel = button(&gettext("Cancel Reset"));
        let page = self.clone();
        cancel.connect_activated(move |row| {
            let page = page.clone();
            confirm(
                row,
                &gettext("Cancel Reset?"),
                &gettext("If you want to reset it later, the 7 days start again"),
                &gettext("Cancel _Reset"),
                move || {
                    let request = call(functions::cancel_password_reset(client_id()));
                    let shown = page.clone();
                    page.request(request, None, move |_| shown.reload());
                },
            );
        });
        waiting.add(&cancel);
        waiting
    }
}

fn wait_label(seconds: i64) -> String {
    let hours = (seconds as i32 + 3599) / 3600;
    if hours > 24 {
        super::days_label((hours + 23) / 24)
    } else {
        gettextrs::ngettext("{count} hour", "{count} hours", hours as u32)
            .replace("{count}", &hours.to_string())
    }
}

async fn load() -> Result<PasswordState, TdError> {
    state_of(functions::get_password_state(client_id())).await
}

fn set_password(
    current: String,
    new: &str,
    hint: &str,
    email: Option<String>,
) -> impl Future<Output = Result<PasswordState, TdError>> + 'static {
    let has_email = email.is_some();
    state_of(functions::set_password(
        current,
        new.to_owned(),
        hint.to_owned(),
        has_email,
        email.unwrap_or_default(),
        client_id(),
    ))
}

async fn state_of(
    request: impl Future<Output = Result<enums::PasswordState, Error>>,
) -> Result<PasswordState, TdError> {
    call(request)
        .await
        .map(|enums::PasswordState::PasswordState(state)| state)
}
