//! Who is banned from all chats of the community.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use tdlib_rs::enums::{CommunityBannedMembers, MessageSender};
use tdlib_rs::functions;
use tdlib_rs::types::CommunityBannedMember;

use super::frame::Frame;
use super::rows::{Listing, chat_row};
use crate::components::widgets::icon_button;
use crate::features::members;
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};

/// The most that Telegram gives at once.
const PAGE_SIZE: i32 = 200;

struct Removed {
    frame: Frame,
    listing: Listing,
    group: adw::PreferencesGroup,
    count: Cell<usize>,
}

pub(super) fn open(frame: &Frame) {
    let removed = Rc::new(Removed {
        frame: frame.clone(),
        listing: Listing::new("ggram-person-symbolic", &gettext("No Removed Users")),
        group: adw::PreferencesGroup::builder()
            .description(gettext(
                "Banned users are removed from the community and can only come back if added by an admin.",
            ))
            .build(),
        count: Cell::default(),
    });
    removed.listing.page.add(&removed.group);
    removed.load();
    frame.push(&gettext("Removed Users"), &removed.listing.root, None);
}

impl Removed {
    fn load(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_community_banned_members(
                this.frame.community_id,
                String::new(),
                this.count.get() as i32,
                PAGE_SIZE,
                client_id(),
            );
            let found = match call(request).await {
                Ok(CommunityBannedMembers::CommunityBannedMembers(found)) => found.members,
                Err(error) => {
                    this.frame.toast(&error.to_string());
                    Vec::new()
                }
            };
            for member in &found {
                if let MessageSender::User(user) = &member.member_id {
                    members::know_person(&this.frame.store, user.user_id).await;
                }
                this.group.add(&this.row(member));
            }
            this.count.set(this.count.get() + found.len());
            this.listing.show(this.count.get() == 0);
        });
    }

    fn row(self: &Rc<Self>, member: &CommunityBannedMember) -> adw::ActionRow {
        let id = match &member.member_id {
            MessageSender::User(user) => user.user_id,
            MessageSender::Chat(chat) => chat.chat_id,
        };
        let row = chat_row(&self.frame, id, &format::format_day(member.ban_date));
        let unban = icon_button("ggram-close-symbolic", &gettext("Unban"));
        unban.set_css_classes(&["circular"]);
        let (this, shown, member_id) = (
            Rc::downgrade(self),
            row.downgrade(),
            member.member_id.clone(),
        );
        unban.connect_clicked(move |_| {
            let (Some(this), Some(row)) = (this.upgrade(), shown.upgrade()) else {
                return;
            };
            row.set_sensitive(false);
            let member_id = member_id.clone();
            relm4::spawn_local(async move {
                let id = this.frame.community_id;
                let request =
                    functions::toggle_community_member_is_banned(id, member_id, false, client_id());
                if let Err(error) = call(request).await {
                    row.set_sensitive(true);
                    this.frame.toast(&error.to_string());
                    return;
                }
                this.group.remove(&row);
                this.count.set(this.count.get().saturating_sub(1));
                this.listing.show(this.count.get() == 0);
                let _ = super::load(&this.frame.store, id).await;
            });
        });
        row.add_suffix(&unban);
        row
    }
}
