//! The dialog for what one member of a group may do, and until when.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatMemberStatus;
use tdlib_rs::functions;
use tdlib_rs::types::{
    ChatMember, ChatMemberStatusMember, ChatMemberStatusRestricted, ChatPermissions,
};

use super::admin::person_group;
use super::load::{id_of, sender_of, tile};
use super::permissions::switches;
use super::{Group, own_place, rights};
use crate::components::widgets::ask_before_discarding;
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::SharedStore;

const WIDTH: i32 = 420;
const DAY: i32 = 24 * 60 * 60;

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    group: Group,
    member: &ChatMember,
    on_saved: impl Fn() + 'static,
) {
    let member_id = id_of(&member.member_id);
    let place = own_place(&store.borrow(), group);
    let (Some((_, everyone)), Some(person)) = (place, tile(store, member_id)) else {
        return;
    };
    let (current, until, is_member) = match &member.status {
        ChatMemberStatus::Restricted(restricted) => (
            restricted.permissions.clone(),
            Some(restricted.restricted_until_date),
            restricted.is_member,
        ),
        _ => (everyone.clone(), None, true),
    };

    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let page = adw::PreferencesPage::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(gettext("User Restrictions"))
        .content_width(WIDTH)
        .content_height(640)
        .child(&view)
        .build();
    let changed = save.downgrade();
    ask_before_discarding(&dialog, move || {
        changed.upgrade().is_some_and(|save| save.is_sensitive())
    });

    let permissions = Rc::new(RefCell::new(current));
    let can_save = save.clone();
    let what = adw::PreferencesGroup::builder()
        .title(gettext("What Can This User Do?"))
        .build();
    // Nobody gets more than the group allows everyone.
    let allowed = everyone.clone();
    for row in switches(
        group,
        &permissions,
        move |permission| permission.is_on(&allowed),
        move || can_save.set_sensitive(true),
    ) {
        what.add(&row);
    }

    let mut terms = vec![
        (gettext("1 day"), Some(DAY)),
        (gettext("1 week"), Some(7 * DAY)),
        (gettext("1 month"), Some(30 * DAY)),
        (gettext("Forever"), None),
    ];
    // The running term stays until another one is picked.
    let kept = until.filter(|until| *until != 0);
    if let Some(until) = kept {
        terms.insert(0, (format::format_date(until), None));
    }
    let labels: Vec<&str> = terms.iter().map(|(label, _)| label.as_str()).collect();
    let duration = adw::ComboRow::builder()
        .title(gettext("Restrict for"))
        .model(&gtk::StringList::new(&labels))
        .selected(if kept.is_some() {
            0
        } else {
            labels.len() as u32 - 1
        })
        .build();
    let can_save = save.clone();
    duration.connect_selected_notify(move |_| can_save.set_sensitive(true));
    let when = adw::PreferencesGroup::new();
    when.add(&duration);

    page.add(&person_group(&person));
    page.add(&what);
    page.add(&when);

    let (closing, is_saving) = (dialog.downgrade(), Cell::new(false));
    let on_saved = Rc::new(on_saved);
    save.connect_clicked(move |save| {
        if is_saving.get() {
            return;
        }
        let picked = duration.selected() as usize;
        let until = match terms.get(picked).and_then(|(_, seconds)| *seconds) {
            Some(seconds) => now() + seconds,
            None if picked == 0 => kept.unwrap_or_default(),
            None => 0,
        };
        let status = status(&permissions.borrow(), &everyone, is_member, until, group);
        save.set_sensitive(false);
        let (save, toasts) = (save.clone(), toasts.clone());
        let (closing, on_saved) = (closing.clone(), on_saved.clone());
        relm4::spawn_local(async move {
            let request = functions::set_chat_member_status(
                group.chat_id,
                sender_of(member_id),
                status,
                client_id(),
            );
            match call(request).await {
                Ok(()) => {
                    if let Some(dialog) = closing.upgrade() {
                        dialog.force_close();
                    }
                    on_saved();
                }
                Err(error) => {
                    save.set_sensitive(true);
                    let toast = adw::Toast::builder()
                        .title(error.to_string())
                        .use_markup(false)
                        .build();
                    toasts.add_toast(toast);
                }
            }
        });
    });
    dialog.present(Some(parent));
}

fn now() -> i32 {
    glib::DateTime::now_utc().map_or(0, |now| now.to_unix() as i32)
}

/// Someone with everything that the others have is a plain member again.
fn status(
    permissions: &ChatPermissions,
    everyone: &ChatPermissions,
    is_member: bool,
    until: i32,
    group: Group,
) -> ChatMemberStatus {
    let is_free = rights::permissions(group)
        .iter()
        .all(|permission| permission.is_on(permissions) || !permission.is_on(everyone));
    if is_free {
        return if is_member {
            ChatMemberStatus::Member(ChatMemberStatusMember::default())
        } else {
            ChatMemberStatus::Left
        };
    }
    ChatMemberStatus::Restricted(ChatMemberStatusRestricted {
        is_member,
        restricted_until_date: until,
        permissions: permissions.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::members::GroupKind;

    #[test]
    fn a_member_with_every_permission_is_free() {
        let group = Group {
            chat_id: -1,
            id: 1,
            kind: GroupKind::Super,
            is_channel: false,
            is_forum: false,
        };
        let everyone = ChatPermissions {
            can_send_basic_messages: true,
            can_send_photos: true,
            ..ChatPermissions::default()
        };
        let free = status(&everyone, &everyone, true, 0, group);
        assert!(matches!(free, ChatMemberStatus::Member(_)));

        let less = ChatPermissions {
            can_send_photos: false,
            ..everyone.clone()
        };
        let restricted = status(&less, &everyone, true, 77, group);
        let ChatMemberStatus::Restricted(restricted) = restricted else {
            panic!("not restricted");
        };
        assert_eq!(restricted.restricted_until_date, 77);
    }
}
