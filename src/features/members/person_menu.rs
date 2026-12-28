//! The menu on the photo of someone who wrote in a group.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{gio, glib};
use tdlib_rs::enums::{self, ChatMemberStatus, MessageSender};
use tdlib_rs::functions;
use tdlib_rs::types::ChatMember;

use super::rights::{self, Powers};
use super::{Group, admin, id_of, own_place, restrict};
use crate::components::widgets::{MenuEntry, MenuParts, fill_menu, menu_item, popup_menu};
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::{self, SharedStore, Store};

/// The actions are those of the messages.
pub fn popup(parent: &gtk::Widget, chat_id: i64, sender: &MessageSender, (x, y): (f64, f64)) {
    let Some(store) = store::shared() else {
        return;
    };
    let id = id_of(sender);
    let menu = gio::Menu::new();
    fill_menu(&menu, &entries(&store.borrow(), chat_id, id));
    let sender = sender.clone();
    popup_menu(Some(parent), &menu, x, y, &move |menu: &MenuParts| {
        add_powers(menu, &store, chat_id, &sender);
    });
}

fn entries(store: &Store, chat_id: i64, id: i64) -> Vec<MenuEntry> {
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(id.into()),
    };
    let is_other = id > 0 && id != store.my_id();
    let can_write = (store.chats.get(&chat_id)).is_some_and(|chat| store.can_send(chat));
    let has_name = id > 0
        || (store.chats.get(&id))
            .and_then(|chat| store.usernames(chat))
            .is_some_and(|names| !names.active_usernames.is_empty());
    [
        Some(entry(gettext("Open Profile"), "msg.person")),
        is_other.then(|| entry(gettext("Send Message"), "msg.write-to")),
        (has_name && can_write).then(|| entry(gettext("Mention"), "msg.mention")),
        Some(entry(gettext("Search Messages"), "msg.search-from")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What an administrator can do to a member, once Telegram told what the member is.
fn add_powers(menu: &MenuParts, store: &SharedStore, chat_id: i64, sender: &MessageSender) {
    let place = {
        let store = store.borrow();
        let group = (store.chats.get(&chat_id)).and_then(|chat| Group::of(&store, chat));
        group.and_then(|group| Some((group, own_place(&store, group)?.0)))
    };
    let Some((group, own)) = place else {
        return;
    };
    let is_admin = rights::can_restrict(&own) || rights::can_promote(&own);
    if !is_admin || id_of(sender) == store.borrow().my_id() {
        return;
    }

    let (popover, items) = (menu.popover.downgrade(), menu.items.downgrade());
    let (store, sender) = (store.clone(), sender.clone());
    glib::spawn_future_local(async move {
        let request = functions::get_chat_member(chat_id, sender, client_id());
        let Ok(enums::ChatMember::ChatMember(member)) = call(request).await else {
            return;
        };
        let (Some(popover), Some(items)) = (popover.upgrade(), items.upgrade()) else {
            return;
        };
        add_lines(&popover, &items, &store, group, &own, &member);
    });
}

fn add_lines(
    popover: &gtk::Popover,
    items: &gtk::Box,
    store: &SharedStore,
    group: Group,
    own: &ChatMemberStatus,
    member: &ChatMember,
) {
    let powers = Powers::over(group, own, &member.status);
    let can_change_rights = powers.can_promote || powers.can_edit_rights;
    if !can_change_rights && !powers.can_restrict {
        return;
    }
    items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let add = |label: String, icon, present: fn(&gtk::Widget, &SharedStore, Group, &ChatMember)| {
        let (button, _) = menu_item(&label, Some(icon));
        let (popover, store, member) = (popover.downgrade(), store.clone(), member.clone());
        button.connect_clicked(move |_| {
            let Some(popover) = popover.upgrade() else {
                return;
            };
            popover.popdown();
            if let Some(parent) = popover.parent() {
                present(&parent, &store, group, &member);
            }
        });
        items.append(&button);
    };
    if powers.can_restrict {
        add(
            gettext("Restrict…"),
            "ggram-lock-symbolic",
            |parent, store, group, member| restrict::present(parent, store, group, member, || {}),
        );
    }
    if can_change_rights {
        let label = if powers.can_promote {
            gettext("Promote to Admin…")
        } else {
            gettext("Edit Admin Rights…")
        };
        add(
            label,
            "ggram-star-symbolic",
            |parent, store, group, member| admin::present(parent, store, group, member, || {}),
        );
    }
}
