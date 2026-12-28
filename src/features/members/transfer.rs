//! Handing a group or channel over to one of its admins.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{CanTransferOwnershipResult, ChatMemberStatus, UserType};
use tdlib_rs::functions;

use super::Group;
use crate::components::form_page::{button, focus, password, say_wrong};
use crate::components::widgets::{ask_before_discarding, confirm};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::Store;

const WIDTH: i32 = 380;

/// Only the owner hands it over, and only to a person.
pub(super) fn is_offered(store: &Store, own: &ChatMemberStatus, member_id: i64) -> bool {
    let user = store.users.get(&member_id);
    matches!(own, ChatMemberStatus::Creator(_))
        && user.is_some_and(|user| matches!(user.r#type, UserType::Regular))
}

pub(super) fn label(group: Group) -> String {
    if group.is_channel {
        gettext("Transfer Channel Ownership")
    } else {
        gettext("Transfer Group Ownership")
    }
}

/// `title` is the chat's, `name` the new owner's. `on_done` runs once Telegram did it.
pub(super) fn ask(
    parent: &impl IsA<gtk::Widget>,
    group: Group,
    member_id: i64,
    (title, name): (&str, &str),
    on_error: impl Fn(&TdError) + 'static,
    on_done: impl Fn() + 'static,
) {
    let body = if group.is_channel {
        gettext(
            "This will transfer the full owner rights for {title} to {name}.\n\nYou will no longer be considered the creator of the channel. The new owner will be free to remove any of your admin privileges or even ban you.",
        )
    } else {
        gettext(
            "This will transfer the full owner rights for {title} to {name}.\n\nYou will no longer be considered the creator of the group. The new owner will be free to remove any of your admin privileges or even ban you.",
        )
    };
    let body = body.replace("{title}", title).replace("{name}", name);
    let (window, on_error) = (parent.clone().upcast::<gtk::Widget>(), Rc::new(on_error));
    let on_done: Rc<dyn Fn()> = Rc::new(on_done);
    confirm(
        parent,
        &label(group),
        &body,
        &gettext("_Change Owner"),
        move || {
            let (window, on_error, on_done) = (window.clone(), on_error.clone(), on_done.clone());
            relm4::spawn_local(async move {
                match call(functions::can_transfer_ownership(client_id())).await {
                    Ok(CanTransferOwnershipResult::Ok) => {
                        ask_password(&window, group, member_id, on_done);
                    }
                    Ok(_) => explain_rules(&window),
                    Err(error) => on_error(&error),
                }
            });
        },
    );
}

/// Telegram wants the password and the login to be old enough.
fn explain_rules(parent: &gtk::Widget) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Security Check")),
        Some(&gettext(
            "You can only confirm this action if:\n\n• Two-Step Verification is active and has been enabled for your account for more than 7 days.\n\n• Your Two-Step Verification password has not been changed in the last 7 days.\n\n• You have been logged in on this device for more than 24 hours.",
        )),
    );
    dialog.add_response("close", &gettext("_Close"));
    dialog.present(Some(parent));
}

fn ask_password(parent: &gtk::Widget, group: Group, member_id: i64, on_done: Rc<dyn Fn()>) {
    let field = password(&gettext("Password"));
    let accept = button(&gettext("Change Owner"));
    accept.add_css_class("destructive-action");
    accept.set_sensitive(false);
    let fields = adw::PreferencesGroup::builder()
        .description(gettext(
            "Please enter your Two-Step Verification password to complete the transfer",
        ))
        .build();
    fields.add(&field);
    let actions = adw::PreferencesGroup::new();
    actions.add(&accept);
    let page = adw::PreferencesPage::new();
    page.add(&fields);
    page.add(&actions);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(gettext("Two-Step Verification"))
        .content_width(WIDTH)
        .child(&view)
        .build();
    let typed = field.downgrade();
    ask_before_discarding(&dialog, move || {
        typed
            .upgrade()
            .is_some_and(|field| !field.text().is_empty())
    });

    let button = accept.downgrade();
    field.connect_changed(move |field| {
        if let Some(button) = button.upgrade() {
            button.set_sensitive(!field.text().is_empty());
        }
    });
    let is_busy = Rc::new(Cell::new(false));
    let (entry, shown) = (field.downgrade(), dialog.downgrade());
    let send = move || {
        let Some(entry) = entry.upgrade().filter(|entry| !entry.text().is_empty()) else {
            return;
        };
        if is_busy.replace(true) {
            return;
        }
        let (is_busy, shown, on_done) = (is_busy.clone(), shown.clone(), on_done.clone());
        relm4::spawn_local(async move {
            let password = entry.text().into();
            let request =
                functions::transfer_chat_ownership(group.chat_id, member_id, password, client_id());
            let result = call(request).await;
            is_busy.set(false);
            match result {
                Ok(()) => {
                    if let Some(dialog) = shown.upgrade() {
                        dialog.force_close();
                    }
                    on_done();
                }
                Err(error) => say_wrong(&entry, &error.to_string()),
            }
        });
    };
    let press = send.clone();
    accept.connect_activated(move |_| press());
    field.connect_entry_activated(move |_| send());
    focus(&field);
    dialog.present(Some(parent));
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use tdlib_rs::enums::Update;
    use tdlib_rs::types::{ChatMemberStatusCreator, UpdateUser, UserTypeBot};

    use super::*;
    use crate::bench::fixtures;

    #[test]
    fn only_the_owner_hands_over_and_never_to_a_bot() {
        let mut store = Store::default();
        let mut bot = fixtures::user(2);
        bot.r#type = UserType::Bot(UserTypeBot::default());
        for user in [fixtures::user(1), bot] {
            store.apply(Update::User(UpdateUser { user }));
        }
        let owner = ChatMemberStatus::Creator(ChatMemberStatusCreator::default());
        assert!(is_offered(&store, &owner, 1));
        assert!(!is_offered(&store, &owner, 2));
        assert!(!is_offered(&store, &owner, 3));
        assert!(!is_offered(&store, &ChatMemberStatus::Left, 1));
    }
}
