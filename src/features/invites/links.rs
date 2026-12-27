//! The page with the links of one administrator.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{ChatInviteLink as Answer, ChatInviteLinkCounts, ChatInviteLinks};
use tdlib_rs::functions;
use tdlib_rs::types::ChatInviteLink;

use super::row::{Change, link_row, person_row};
use super::{editor, row};
use crate::components::widgets::confirm;
use crate::features::members::Frame;
use crate::libs::tdlib::{TdError, call, client_id};

const LIMIT: i32 = 100;

/// The page keeps this; the rows hold it weakly.
struct Links {
    frame: Frame,
    creator: i64,
    is_mine: bool,
    page: adw::PreferencesPage,
    groups: RefCell<Vec<adw::PreferencesGroup>>,
}

#[derive(Default)]
struct Loaded {
    active: Vec<ChatInviteLink>,
    revoked: Vec<ChatInviteLink>,
    /// Other administrators with how many links they have; only the owner sees them.
    others: Vec<(i64, i32)>,
}

pub fn open(frame: &Frame) {
    let Some(me) = frame.store.borrow().my_user().map(|user| user.id) else {
        return;
    };
    open_of(frame, me, true);
}

fn open_of(frame: &Frame, creator: i64, is_mine: bool) {
    let page = adw::PreferencesPage::new();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let title = if is_mine {
        gettext("Invite Links")
    } else {
        frame.name_of(creator)
    };
    let shown = adw::NavigationPage::new(&view, &title);
    let links = Rc::new(Links {
        frame: frame.clone(),
        creator,
        is_mine,
        page,
        groups: RefCell::default(),
    });
    // Also after a visit to a link's own page, where people may have been let in.
    shown.connect_showing(move |_| links.reload());
    frame.push(&shown);
}

impl Links {
    fn reload(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            match this.load().await {
                Ok(loaded) => this.show(loaded),
                Err(error) => this.frame.toast(&error.to_string()),
            }
        });
    }

    async fn load(&self) -> Result<Loaded, TdError> {
        let chat_id = self.frame.group.chat_id;
        let mut active = self.links(false).await?;
        if self.is_mine && !active.iter().any(|link| link.is_primary) {
            let request = functions::replace_primary_chat_invite_link(chat_id, client_id());
            let Answer::ChatInviteLink(primary) = call(request).await?;
            active.insert(0, primary);
        }
        let revoked = self.links(true).await?;
        let others = if self.is_mine && self.frame.is_owner() {
            let request = functions::get_chat_invite_link_counts(chat_id, client_id());
            let ChatInviteLinkCounts::ChatInviteLinkCounts(counts) = call(request).await?;
            let counts = counts.invite_link_counts.into_iter();
            counts
                .filter(|count| count.user_id != self.creator && count.invite_link_count > 0)
                .map(|count| (count.user_id, count.invite_link_count))
                .collect()
        } else {
            Vec::new()
        };
        for (id, _) in &others {
            self.frame.know(*id).await;
        }
        Ok(Loaded {
            active,
            revoked,
            others,
        })
    }

    async fn links(&self, is_revoked: bool) -> Result<Vec<ChatInviteLink>, TdError> {
        let request = functions::get_chat_invite_links(
            self.frame.group.chat_id,
            self.creator,
            is_revoked,
            0,
            String::new(),
            LIMIT,
            client_id(),
        );
        let ChatInviteLinks::ChatInviteLinks(links) = call(request).await?;
        Ok(links.invite_links)
    }

    fn show(self: &Rc<Self>, loaded: Loaded) {
        for group in self.groups.take() {
            self.page.remove(&group);
        }
        let (primary, more): (Vec<_>, Vec<_>) =
            loaded.active.into_iter().partition(|link| link.is_primary);
        let groups = [
            self.primary_group(&primary),
            self.more_group(&more),
            self.others_group(&loaded.others),
            self.revoked_group(&loaded.revoked),
        ];
        let groups: Vec<_> = groups.into_iter().flatten().collect();
        for group in &groups {
            self.page.add(group);
        }
        self.groups.replace(groups);
    }

    fn row(self: &Rc<Self>, link: &ChatInviteLink) -> adw::ActionRow {
        let this = Rc::downgrade(self);
        link_row(&self.frame, link, move |change| {
            if let Some(this) = this.upgrade() {
                this.change(change);
            }
        })
    }

    fn primary_group(self: &Rc<Self>, links: &[ChatInviteLink]) -> Option<adw::PreferencesGroup> {
        let link = links.first()?;
        let description = if self.frame.group.is_channel {
            gettext(
                "Anyone who has Telegram installed will be able to join your channel by following this link.",
            )
        } else {
            gettext(
                "Anyone who has Telegram installed will be able to join your group by following this link.",
            )
        };
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Permanent Link"))
            .description(description)
            .build();
        group.add(&self.row(link));
        Some(group)
    }

    fn more_group(self: &Rc<Self>, links: &[ChatInviteLink]) -> Option<adw::PreferencesGroup> {
        if !self.is_mine && links.is_empty() {
            return None;
        }
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Additional Links"))
            .build();
        for link in links {
            group.add(&self.row(link));
        }
        if self.is_mine {
            group.set_description(Some(&gettext(
                "You can create additional invite links that have limited time or number of users.",
            )));
            let create = adw::ButtonRow::builder()
                .title(gettext("Create a New Link"))
                .start_icon_name("list-add-symbolic")
                .build();
            let this = Rc::downgrade(self);
            create.connect_activated(move |_| {
                if let Some(this) = this.upgrade() {
                    this.edit(None);
                }
            });
            group.add(&create);
        }
        Some(group)
    }

    fn others_group(self: &Rc<Self>, others: &[(i64, i32)]) -> Option<adw::PreferencesGroup> {
        if others.is_empty() {
            return None;
        }
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Invite Links Created by Other Admins"))
            .build();
        for &(id, count) in others {
            let links = ngettext(
                "{count} invite link",
                "{count} invite links",
                u32::try_from(count).unwrap_or_default(),
            );
            let row = person_row(
                &self.frame,
                id,
                &links.replace("{count}", &count.to_string()),
            );
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            row.set_activatable(true);
            let frame = self.frame.clone();
            row.connect_activated(move |_| open_of(&frame, id, false));
            group.add(&row);
        }
        Some(group)
    }

    fn revoked_group(self: &Rc<Self>, links: &[ChatInviteLink]) -> Option<adw::PreferencesGroup> {
        if links.is_empty() {
            return None;
        }
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Revoked Links"))
            .build();
        for link in links {
            group.add(&self.row(link));
        }
        let clear = adw::ButtonRow::builder()
            .title(gettext("Delete All Revoked Links"))
            .build();
        clear.add_css_class("destructive-action");
        let this = Rc::downgrade(self);
        clear.connect_activated(move |row| {
            let this = this.clone();
            confirm(
                row,
                &gettext("Delete All Revoked Links?"),
                &gettext("Are you sure you want to delete all revoked links?"),
                &gettext("_Delete"),
                move || {
                    if let Some(this) = this.upgrade() {
                        this.change(Change::DeleteAll);
                    }
                },
            );
        });
        group.add(&clear);
        Some(group)
    }

    fn edit(self: &Rc<Self>, link: Option<ChatInviteLink>) {
        let this = Rc::downgrade(self);
        editor::open(&self.frame, link, move |is_new, link| {
            let Some(this) = this.upgrade() else {
                return;
            };
            if is_new {
                row::copy(&this.page, &link.invite_link);
                this.frame
                    .toast(&gettext("Link created and copied to clipboard"));
            }
            this.reload();
        });
    }

    fn change(self: &Rc<Self>, change: Change) {
        if let Change::Edit(link) = change {
            return self.edit(Some(link));
        }
        let this = self.clone();
        relm4::spawn_local(async move {
            let result = this.send(change).await;
            if let Err(error) = result {
                this.frame.toast(&error.to_string());
            }
            this.reload();
        });
    }

    async fn send(&self, change: Change) -> Result<(), TdError> {
        let (chat_id, id) = (self.frame.group.chat_id, client_id());
        match change {
            Change::Edit(_) => Ok(()),
            // Telegram makes a new permanent link by itself.
            Change::Revoke(link) => {
                call(functions::revoke_chat_invite_link(chat_id, link, id)).await?;
                Ok(())
            }
            Change::Delete(link) => {
                call(functions::delete_revoked_chat_invite_link(
                    chat_id, link, id,
                ))
                .await
            }
            Change::DeleteAll => {
                let request =
                    functions::delete_all_revoked_chat_invite_links(chat_id, self.creator, id);
                call(request).await
            }
        }
    }
}
