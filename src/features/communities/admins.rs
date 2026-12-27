//! Who helps to run the community, and what each of them may do.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use tdlib_rs::enums::{CommunityAdministrators, CommunityMemberStatus};
use tdlib_rs::functions;
use tdlib_rs::types::{CommunityAdministrator, CommunityAdministratorRights};

use super::frame::Frame;
use super::rows::{Listing, chat_row, main_button};
use crate::components::widgets::{confirm, icon_button};
use crate::features::folder_editor::chat_picker;
use crate::features::members;
use crate::libs::tdlib::{TdError, call, client_id};

type Flag = fn(&mut CommunityAdministratorRights) -> &mut bool;

const RIGHTS: [(fn() -> String, Flag); 4] = [
    (
        || gettext("Change Community Info"),
        |rights| &mut rights.can_change_info,
    ),
    (
        || gettext("Manage Chats"),
        |rights| &mut rights.can_edit_chat_list,
    ),
    (
        || gettext("Ban Users"),
        |rights| &mut rights.can_ban_members,
    ),
    (
        || gettext("Add New Admins"),
        |rights| &mut rights.can_promote_members,
    ),
];

struct Admins {
    frame: Frame,
    listing: Listing,
    group: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
}

pub(super) fn open(frame: &Frame) {
    let admins = Rc::new(Admins {
        frame: frame.clone(),
        listing: Listing::new("ggram-star-symbolic", &gettext("No Administrators")),
        group: adw::PreferencesGroup::new(),
        rows: RefCell::default(),
    });
    admins.listing.page.add(&admins.group);
    admins.load();
    let add = frame.powers().can_promote.then(|| {
        let add = icon_button("list-add-symbolic", &gettext("Add Admin"));
        let admins = admins.clone();
        add.connect_clicked(move |_| admins.pick());
        add
    });
    frame.push(
        &gettext("Administrators"),
        &admins.listing.root,
        add.as_ref(),
    );
}

impl Admins {
    fn load(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let id = this.frame.community_id;
            let found = match call(functions::get_community_administrators(id, client_id())).await {
                Ok(CommunityAdministrators::CommunityAdministrators(found)) => found.administrators,
                Err(error) => {
                    this.frame.toast(&error.to_string());
                    Vec::new()
                }
            };
            for admin in &found {
                members::know_person(&this.frame.store, admin.user_id).await;
            }
            for row in this.rows.take() {
                this.group.remove(&row);
            }
            for admin in &found {
                let row = this.row(admin);
                this.group.add(&row);
                this.rows.borrow_mut().push(row);
            }
            this.listing.show(found.is_empty());
        });
    }

    fn row(self: &Rc<Self>, admin: &CommunityAdministrator) -> adw::ActionRow {
        let (role, rights) = match &admin.status {
            CommunityMemberStatus::Creator => (gettext("owner"), None),
            CommunityMemberStatus::Administrator(status) => (
                gettext("admin"),
                status.can_be_edited.then(|| status.rights.clone()),
            ),
            _ => (String::new(), None),
        };
        let row = chat_row(&self.frame, admin.user_id, &role);
        if let Some(rights) = rights {
            row.set_activatable(true);
            row.add_suffix(&relm4::gtk::Image::from_icon_name("go-next-symbolic"));
            let (this, user_id) = (Rc::downgrade(self), admin.user_id);
            row.connect_activated(move |_| {
                if let Some(this) = this.upgrade() {
                    this.edit(user_id, rights.clone(), true);
                }
            });
        }
        row
    }

    /// Telegram lists no members of a community, so the user picks among the own chats.
    fn pick(self: &Rc<Self>) {
        let Some(navigation) = self.frame.navigation() else {
            return;
        };
        let (this, store) = (self.clone(), self.frame.store.clone());
        relm4::spawn_local(async move {
            let among = match members::contacts(&store).await {
                Ok(contacts) => contacts,
                Err(error) => return this.frame.toast(&error.to_string()),
            };
            let request = chat_picker::Request {
                title: gettext("Add Admin"),
                picked: Vec::new(),
                among: Some(among),
                limit: 1,
            };
            chat_picker::present(&navigation, &store, request, move |picked| {
                if let Some(&user_id) = picked.first() {
                    let mut rights = CommunityAdministratorRights {
                        can_manage_community: true,
                        ..CommunityAdministratorRights::default()
                    };
                    let powers = this.frame.powers();
                    rights.can_change_info = powers.can_change_info;
                    rights.can_edit_chat_list = powers.can_edit_chats;
                    rights.can_ban_members = powers.can_ban;
                    this.edit(user_id, rights, false);
                }
            });
        });
    }

    fn edit(self: &Rc<Self>, user_id: i64, rights: CommunityAdministratorRights, is_admin: bool) {
        let person = adw::PreferencesGroup::new();
        person.add(&chat_row(&self.frame, user_id, ""));
        let powers = self.frame.powers();
        let own = CommunityAdministratorRights {
            can_manage_community: true,
            can_change_info: powers.can_change_info,
            can_edit_chat_list: powers.can_edit_chats,
            can_promote_members: powers.can_promote,
            can_ban_members: powers.can_ban,
        };
        let switches = adw::PreferencesGroup::builder()
            .title(gettext("What Can This Admin Do?"))
            .build();
        let rights = Rc::new(RefCell::new(rights));
        for (label, flag) in RIGHTS {
            let row = adw::SwitchRow::builder()
                .title(label())
                .active(*flag(&mut rights.borrow_mut()))
                .sensitive(*flag(&mut own.clone()))
                .build();
            let changed = rights.clone();
            row.connect_active_notify(move |row| {
                *flag(&mut changed.borrow_mut()) = row.is_active();
            });
            switches.add(&row);
        }
        let page = adw::PreferencesPage::new();
        page.add(&person);
        page.add(&switches);

        let save = main_button(&if is_admin {
            gettext("Save")
        } else {
            gettext("Promote")
        });
        let (this, chosen) = (self.clone(), rights);
        save.connect_clicked(move |button| {
            button.set_sensitive(false);
            let rights = chosen.borrow().clone();
            let button = button.clone();
            this.set(user_id, Some(rights), move || button.set_sensitive(true));
        });
        if is_admin {
            let dismiss = adw::ButtonRow::builder()
                .title(gettext("Dismiss Admin"))
                .build();
            dismiss.add_css_class("destructive-action");
            let name = self
                .frame
                .store
                .borrow()
                .sender_name(&members::sender_of(user_id));
            let body = gettext("{name} will stay as a member without these rights.")
                .replace("{name}", &name);
            let this = self.clone();
            dismiss.connect_activated(move |button| {
                let this = this.clone();
                confirm(
                    button,
                    &gettext("Dismiss Admin?"),
                    &body,
                    &gettext("_Dismiss"),
                    move || this.set(user_id, None, || {}),
                );
            });
            let last = adw::PreferencesGroup::new();
            last.add(&dismiss);
            page.add(&last);
        }
        self.frame
            .push(&gettext("Admin Rights"), &page, Some(&save));
    }

    fn set(
        self: &Rc<Self>,
        user_id: i64,
        rights: Option<CommunityAdministratorRights>,
        on_refused: impl Fn() + 'static,
    ) {
        let this = self.clone();
        relm4::spawn_local(async move {
            match this.send(user_id, rights).await {
                Ok(()) => {
                    if let Some(navigation) = this.frame.navigation() {
                        navigation.pop();
                    }
                    this.load();
                    let _ = super::load(&this.frame.store, this.frame.community_id).await;
                }
                Err(error) => {
                    on_refused();
                    this.frame.toast(&error.to_string());
                }
            }
        });
    }

    async fn send(
        &self,
        user_id: i64,
        rights: Option<CommunityAdministratorRights>,
    ) -> Result<(), TdError> {
        let id = self.frame.community_id;
        let request =
            functions::set_community_member_administrator_rights(id, user_id, rights, client_id());
        call(request).await
    }
}
