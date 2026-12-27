//! The rows of a group's editor that lead to its people, links and permissions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Component, ComponentController, Controller, adw, gtk};
use tdlib_rs::enums::{ChatMember, ChatMemberStatus};
use tdlib_rs::functions;

use super::load::{self, Details};
use super::{
    Filter, Frame, Group, MemberList, MemberListInit, MemberListMsg, MemberListOutput, admin,
    own_place, permissions, rights,
};
use crate::components::widgets::{hint, icon_button};
use crate::features::{invites, recent_actions};
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::{SharedStore, Store};

/// Whether the user has more to say in the group than its other members.
pub fn is_manager(store: &Store, chat_id: i64) -> bool {
    let status = store
        .chats
        .get(&chat_id)
        .and_then(|chat| store.member_status(chat));
    matches!(
        status,
        Some(ChatMemberStatus::Creator(_) | ChatMemberStatus::Administrator(_))
    )
}

/// The pages behind the rows; the dialog holds them.
struct Pages {
    frame: Frame,
    lists: RefCell<Vec<(adw::NavigationPage, Controller<MemberList>)>>,
}

/// The dialog that the rows are in.
pub struct Place {
    pub dialog: adw::Dialog,
    pub navigation: adw::NavigationView,
    pub toasts: adw::ToastOverlay,
}

/// `None` for someone who can't change anything here. The rows fill in once Telegram answers.
pub fn rows(
    store: &SharedStore,
    group: Group,
    place: Place,
    on_person: impl Fn(i64) + 'static,
) -> Option<adw::PreferencesGroup> {
    if !is_manager(&store.borrow(), group.chat_id) {
        return None;
    }
    let (own, _) = own_place(&store.borrow(), group)?;
    let pages = Rc::new(Pages {
        frame: Frame::new(store, group, &place.navigation, &place.toasts, on_person),
        lists: RefCell::default(),
    });
    let list = |title: String, icon: &str, filter: Filter| {
        let shown = title.clone();
        pages.row(&title, icon, move |pages, _| {
            pages.show_list(&shown, filter);
        })
    };
    let can_restrict = rights::can_restrict(&own);
    let can_manage_links = rights::can_manage_links(&own);

    let subscribers = group.is_channel.then(|| {
        list(
            gettext("Subscribers"),
            "ggram-users-symbolic",
            Filter::Everyone,
        )
    });
    let administrators = list(
        gettext("Administrators"),
        "ggram-star-symbolic",
        Filter::Administrators,
    );
    let links = can_manage_links.then(|| {
        pages.row(
            &gettext("Invite Links"),
            "ggram-link-symbolic",
            |pages, _| invites::links::open(&pages.frame),
        )
    });
    let requests = can_manage_links.then(|| {
        pages.row(
            &gettext("Join Requests"),
            "ggram-person-add-symbolic",
            |pages, _| invites::requests::open(&pages.frame, ""),
        )
    });
    let permissions = (!group.is_channel && can_restrict).then(|| {
        pages.row(
            &gettext("Permissions"),
            "ggram-lock-symbolic",
            |pages, details| pages.show_permissions(details),
        )
    });
    let removed = (!group.is_basic() && can_restrict).then(|| {
        list(
            gettext("Removed Users"),
            "ggram-delete-symbolic",
            Filter::Removed,
        )
    });
    let actions = (!group.is_basic()).then(|| {
        pages.row(
            &gettext("Recent Actions"),
            "ggram-clock-symbolic",
            |pages, _| recent_actions::open(&pages.frame),
        )
    });
    let shown = adw::PreferencesGroup::new();
    let rows = [
        subscribers.as_ref(),
        Some(&administrators),
        links.as_ref(),
        requests.as_ref(),
        permissions.as_ref(),
        removed.as_ref(),
        actions.as_ref(),
    ];
    for row in rows.into_iter().flatten() {
        shown.add(&row.root);
    }

    let owned = RefCell::new(Some(pages.clone()));
    place.dialog.connect_closed(move |_| drop(owned.take()));
    let known = store.clone();
    let fill = Rc::new(move |details: Details| {
        administrators.fill(details, details.administrators);
        if let Some(row) = &removed {
            row.fill(details, details.removed);
        }
        if let Some(row) = &requests {
            row.fill(details, waiting(&known, group));
        }
        for row in [&permissions, &subscribers, &links, &actions]
            .into_iter()
            .flatten()
        {
            row.fill(details, 0);
        }
    });
    let refresh = move || {
        let fill = fill.clone();
        relm4::spawn_local(async move {
            if let Ok(details) = load::details(group).await {
                fill(details);
            }
        });
    };
    refresh();
    // The numbers can be others after a visit to the lists.
    let pages = Rc::downgrade(&pages);
    place.navigation.connect_popped(move |_, page| {
        if let Some(pages) = pages.upgrade() {
            pages.lists.borrow_mut().retain(|(shown, _)| shown != page);
        }
        refresh();
    });
    Some(shown)
}

/// The switch that divides the group into topics. Only the owner has it; the discussion group of
/// a channel can't have topics.
pub fn topics(
    store: &SharedStore,
    group: Group,
    toasts: &adw::ToastOverlay,
) -> Option<adw::PreferencesGroup> {
    if group.is_basic() || group.is_channel {
        return None;
    }
    let (has_tabs, has_sidebar) = {
        let store = store.borrow();
        let known = store.supergroup(store.chats.get(&group.chat_id)?)?;
        if !matches!(known.status, ChatMemberStatus::Creator(_)) || known.has_linked_chat {
            return None;
        }
        (known.has_forum_tabs, known.has_forum_sidebar)
    };
    let row = adw::SwitchRow::builder()
        .title(gettext("Topics"))
        .active(group.is_forum)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("ggram-chats-symbolic"));
    let toasts = toasts.clone();
    // The switch goes back after an error, which is no wish of the user's.
    let is_reverting = Rc::new(Cell::new(false));
    row.connect_active_notify(move |row| {
        if is_reverting.take() {
            return;
        }
        let request = functions::toggle_supergroup_is_forum(
            group.id,
            row.is_active(),
            has_tabs,
            has_sidebar,
            client_id(),
        );
        let (row, toasts, is_reverting) = (row.clone(), toasts.clone(), is_reverting.clone());
        relm4::spawn_local(async move {
            if let Err(error) = call(request).await {
                let toast = adw::Toast::builder()
                    .title(error.to_string())
                    .use_markup(false)
                    .build();
                toasts.add_toast(toast);
                is_reverting.set(true);
                row.set_active(!row.is_active());
            }
        });
    });
    let shown = adw::PreferencesGroup::new();
    shown.add(&row);
    shown.add(&hint(&gettext(
        "The group chat will be divided into topics created by admins or users.",
    )));
    Some(shown)
}

/// How many people ask to be let in.
fn waiting(store: &SharedStore, group: Group) -> i32 {
    let store = store.borrow();
    let chat = store.chats.get(&group.chat_id);
    chat.and_then(|chat| chat.pending_join_requests.as_ref())
        .map_or(0, |requests| requests.total_count)
}

struct Row {
    root: adw::ActionRow,
    count: gtk::Label,
    details: Rc<RefCell<Option<Details>>>,
}

impl Row {
    fn fill(&self, details: Details, count: i32) {
        self.details.replace(Some(details));
        self.root.set_sensitive(true);
        let label = if count > 0 {
            count.to_string()
        } else {
            String::new()
        };
        self.count.set_label(&label);
    }
}

impl Pages {
    fn row(
        self: &Rc<Self>,
        title: &str,
        icon: &str,
        open: impl Fn(&Rc<Self>, Details) + 'static,
    ) -> Row {
        let root = adw::ActionRow::builder()
            .title(title)
            .activatable(true)
            .sensitive(false)
            .build();
        root.add_prefix(&gtk::Image::from_icon_name(icon));
        let count = gtk::Label::builder()
            .css_classes(["dim-label", "numeric"])
            .build();
        root.add_suffix(&count);
        root.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));

        let details = Rc::new(RefCell::new(None::<Details>));
        let (pages, known) = (Rc::downgrade(self), details.clone());
        root.connect_activated(move |_| {
            let known = *known.borrow();
            if let (Some(pages), Some(details)) = (pages.upgrade(), known) {
                open(&pages, details);
            }
        });
        Row {
            root,
            count,
            details,
        }
    }

    /// Pushes a page with a list, which lives until the page is left.
    fn push_list(
        self: &Rc<Self>,
        title: &str,
        end: Option<&gtk::Button>,
        filter: Filter,
        is_picker: bool,
        on_person: impl Fn(i64) + 'static,
    ) {
        let list = MemberList::builder()
            .launch(MemberListInit {
                store: self.frame.store.clone(),
                filter,
                is_picker,
                has_search: true,
            })
            .connect_receiver({
                let frame = self.frame.clone();
                move |_, output| match output {
                    MemberListOutput::Person(id) => on_person(id),
                    MemberListOutput::Toast(text) => frame.toast(&text),
                }
            });
        list.emit(MemberListMsg::Open(self.frame.group));

        let header = adw::HeaderBar::new();
        if let Some(end) = end {
            header.pack_end(end);
        }
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(list.widget()));
        let page = adw::NavigationPage::new(&view, title);
        self.lists.borrow_mut().push((page.clone(), list));
        self.frame.push(&page);
    }

    fn show_list(self: &Rc<Self>, title: &str, filter: Filter) {
        let can_promote = own_place(&self.frame.store.borrow(), self.frame.group)
            .is_some_and(|(own, _)| rights::can_promote(&own));
        let add = (filter == Filter::Administrators && can_promote).then(|| {
            let add = icon_button("list-add-symbolic", &gettext("Add Admin"));
            let pages = Rc::downgrade(self);
            add.connect_clicked(move |_| {
                if let Some(pages) = pages.upgrade() {
                    pages.pick_admin();
                }
            });
            add
        });
        let frame = self.frame.clone();
        self.push_list(title, add.as_ref(), filter, false, move |id| {
            frame.open_person(id);
        });
    }

    /// Any member can become an administrator.
    fn pick_admin(self: &Rc<Self>) {
        let pages = Rc::downgrade(self);
        let promote = move |id| {
            if let Some(pages) = pages.upgrade() {
                relm4::spawn_local(async move { pages.promote(id).await });
            }
        };
        let title = gettext("Add Admin");
        self.push_list(&title, None, Filter::Everyone, true, promote);
    }

    async fn promote(self: Rc<Self>, id: i64) {
        let Frame { store, group, .. } = &self.frame;
        let request = functions::get_chat_member(group.chat_id, load::sender_of(id), client_id());
        let ChatMember::ChatMember(member) = match call(request).await {
            Ok(member) => member,
            Err(error) => return self.frame.toast(&error.to_string()),
        };
        let Some(navigation) = self.frame.navigation() else {
            return;
        };
        if matches!(member.status, ChatMemberStatus::Creator(_)) {
            return;
        }
        let (pages, list) = (Rc::downgrade(&self), navigation.clone());
        admin::present(&navigation, store, *group, &member, move || {
            if let Some(pages) = pages.upgrade() {
                list.pop();
                pages.reload();
            }
        });
    }

    fn reload(&self) {
        for (_, list) in self.lists.borrow().iter() {
            list.emit(MemberListMsg::Reload);
        }
    }

    fn show_permissions(self: &Rc<Self>, details: Details) {
        let Frame { store, group, .. } = &self.frame;
        let exceptions = (!group.is_basic()).then(|| {
            let row = self.row(
                &gettext("Exceptions"),
                "ggram-person-symbolic",
                |pages, _| pages.show_list(&gettext("Exceptions"), Filter::Restricted),
            );
            row.fill(details, 0);
            let group = adw::PreferencesGroup::builder()
                .description(gettext("Members with permissions of their own"))
                .build();
            group.add(&row.root);
            group
        });
        if let Some(page) = permissions::page(store, *group, details, exceptions) {
            self.frame.push(&page);
        }
    }
}
