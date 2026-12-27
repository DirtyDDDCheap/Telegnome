//! Puts a chat into a community, a new one or one that exists.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{CommunityId, SupergroupFullInfo};
use tdlib_rs::functions;

use super::frame::Frame;
use super::rows::{chat_row, main_button, page_row, visibility};
use super::{load, load_joined};
use crate::components::chat_tile::bind_avatar;
use crate::components::widgets::confirm;
use crate::features::members::Group;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::communities;
use crate::modules::store::SharedStore;

const NAME_MAX: i32 = 128;

/// The rows of a group's editor about its community. The dialog keeps them, so their handlers
/// hold them weakly.
struct Rows {
    frame: Frame,
    group: Group,
    root: adw::PreferencesGroup,
    shown: RefCell<Vec<gtk::Widget>>,
}

/// Only the owner of a group or channel can put it into a community. The rows stay hidden until
/// Telegram tells which one it is in.
pub fn group_rows(
    store: &SharedStore,
    group: Group,
    dialog: &adw::Dialog,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
) -> adw::PreferencesGroup {
    let root = adw::PreferencesGroup::builder().visible(false).build();
    let rows = Rc::new(Rows {
        frame: Frame::new(store, 0, navigation, toasts),
        group,
        root: root.clone(),
        shown: RefCell::default(),
    });
    rows.fill();
    let kept = RefCell::new(Some(rows));
    dialog.connect_closed(move |_| drop(kept.take()));
    root
}

impl Rows {
    fn fill(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let Ok(community_id) = community_of(this.group).await else {
                return;
            };
            if community_id != 0 && this.frame.info_of(community_id).is_none() {
                let _ = load(&this.frame.store, community_id).await;
            }
            let rows: Vec<gtk::Widget> = if community_id == 0 {
                vec![this.add_row().upcast()]
            } else {
                let row = community_row(&this.frame, community_id);
                row.set_subtitle(&gettext("Community"));
                vec![row.upcast(), this.leave_row(community_id).upcast()]
            };
            for row in this.shown.replace(rows) {
                this.root.remove(&row);
            }
            for row in &*this.shown.borrow() {
                this.root.add(row);
            }
            this.root.set_visible(true);
        });
    }

    fn add_row(self: &Rc<Self>) -> adw::ActionRow {
        let title = if self.group.is_channel {
            gettext("Add Channel to a Community")
        } else {
            gettext("Add Group to a Community")
        };
        let this = Rc::downgrade(self);
        page_row(&title, "ggram-users-symbolic", 0, move || {
            if let Some(rows) = this.upgrade() {
                let this = this.clone();
                choose(&rows.frame, rows.group, move || {
                    if let Some(rows) = this.upgrade() {
                        rows.fill();
                    }
                });
            }
        })
    }

    fn leave_row(self: &Rc<Self>, community_id: i64) -> adw::ButtonRow {
        let leave = adw::ButtonRow::builder()
            .title(gettext("Remove from Community"))
            .build();
        leave.add_css_class("destructive-action");
        let body = if self.group.is_channel {
            gettext("Are you sure you want to remove this channel from the community?")
        } else {
            gettext("Are you sure you want to remove this group from the community?")
        };
        let this = Rc::downgrade(self);
        leave.connect_activated(move |button| {
            let this = this.clone();
            confirm(
                button,
                &gettext("Remove from Community?"),
                &body,
                &gettext("_Remove"),
                move || {
                    if let Some(rows) = this.upgrade() {
                        rows.leave(community_id);
                    }
                },
            );
        });
        leave
    }

    fn leave(self: Rc<Self>, community_id: i64) {
        relm4::spawn_local(async move {
            match communities::remove_chat(community_id, self.group.chat_id).await {
                Ok(()) => {
                    let _ = load(&self.frame.store, community_id).await;
                    self.fill();
                }
                Err(error) => self.frame.toast(&error.to_string()),
            }
        });
    }
}

/// 0 for a chat without one.
async fn community_of(group: Group) -> Result<i64, TdError> {
    if group.is_basic() {
        return Ok(0);
    }
    let request = functions::get_supergroup_full_info(group.id, client_id());
    let SupergroupFullInfo::SupergroupFullInfo(info) = call(request).await?;
    Ok(info.community_id)
}

fn community_row(frame: &Frame, id: i64) -> adw::ActionRow {
    let store = frame.store.borrow();
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title_lines(1)
        .build();
    let avatar = adw::Avatar::builder().size(40).show_initials(true).build();
    if let Some(community) = store.communities.get(id) {
        row.set_title(&community.name);
        let photo = community.photo.as_ref().map(|photo| &photo.small);
        bind_avatar(&avatar, &Rc::default(), &community.name, photo, None);
    }
    row.add_prefix(&avatar);
    row
}

/// A new community, or one the user is in.
fn choose(frame: &Frame, group: Group, on_added: impl Fn() + Clone + 'static) {
    let about = if group.is_channel {
        gettext("Make your channel a part of community with multiple related chats.")
    } else {
        gettext("Make your group a part of community with multiple related chats.")
    };
    let create = adw::PreferencesGroup::builder().description(about).build();
    let (opened, added) = (frame.clone(), on_added.clone());
    let row = page_row(
        &gettext("Create Community"),
        "list-add-symbolic",
        0,
        move || create_page(&opened, group, added.clone()),
    );
    create.add(&row);
    let page = adw::PreferencesPage::new();
    page.add(&create);
    frame.push(&gettext("Community"), &page, None);

    let (frame, page) = (frame.clone(), page.downgrade());
    relm4::spawn_local(async move {
        let joined = load_joined().await.unwrap_or_default();
        let existing = adw::PreferencesGroup::builder()
            .title(gettext("Add to an Existing Community"))
            .build();
        for &id in &joined {
            let row = community_row(&frame, id);
            row.set_activatable(true);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let (opened, on_added) = (frame.clone(), on_added.clone());
            row.connect_activated(move |_| {
                let on_added = on_added.clone();
                add_page(&opened, id, group.chat_id, move |_| on_added());
            });
            existing.add(&row);
            show_chat_count(&row, &frame, id);
        }
        if let Some(page) = page.upgrade().filter(|_| !joined.is_empty()) {
            page.add(&existing);
        }
    });
}

fn show_chat_count(row: &adw::ActionRow, frame: &Frame, id: i64) {
    let (row, frame) = (row.clone(), frame.clone());
    relm4::spawn_local(async move {
        if frame.info_of(id).is_none() && load(&frame.store, id).await.is_err() {
            return;
        }
        let count = frame.info_of(id).map_or(0, |info| info.chats.len());
        row.set_subtitle(&chat_count(count));
    });
}

pub(super) fn chat_count(count: usize) -> String {
    ngettext("{count} chat", "{count} chats", count as u32).replace("{count}", &count.to_string())
}

fn create_page(frame: &Frame, group: Group, on_added: impl Fn() + Clone + 'static) {
    let name = adw::EntryRow::builder()
        .title(gettext("Community Name"))
        .max_length(NAME_MAX)
        .build();
    let names = adw::PreferencesGroup::new();
    names.add(&name);
    let chat = adw::PreferencesGroup::new();
    chat.add(&chat_row(
        frame,
        group.chat_id,
        &about_of(frame, group.chat_id),
    ));
    let visibility = visibility();
    let page = adw::PreferencesPage::new();
    for shown in [&names, &chat, &visibility.group] {
        page.add(shown);
    }

    let create = main_button(&gettext("Create"));
    create.set_sensitive(false);
    let button = create.clone();
    name.connect_changed(move |name| button.set_sensitive(!name.text().trim().is_empty()));
    let typed = name.downgrade();
    let shown = frame.clone();
    create.connect_clicked(move |button| {
        let Some(name) = typed.upgrade() else {
            return;
        };
        let name = name.text().trim().to_owned();
        let is_hidden = !visibility.is_first();
        button.set_sensitive(false);
        let (button, frame, on_added) = (button.clone(), shown.clone(), on_added.clone());
        relm4::spawn_local(async move {
            let request = functions::create_community(name, group.chat_id, is_hidden, client_id());
            match call(request).await {
                Ok(CommunityId::CommunityId(made)) => {
                    let _ = load(&frame.store, made.id).await;
                    frame.back_to_start();
                    frame.toast(&gettext("The community is ready"));
                    on_added();
                }
                Err(error) => {
                    button.set_sensitive(true);
                    frame.toast(&error.to_string());
                }
            }
        });
    });
    frame.push(&gettext("New Community"), &page, Some(&create));
    name.grab_focus();
}

fn about_of(frame: &Frame, chat_id: i64) -> String {
    let store = frame.store.borrow();
    let chat = store.chats.get(&chat_id);
    chat.map_or_else(String::new, |chat| store.chat_subtitle(chat))
}

/// The dialog of its own that adds a picked chat.
pub(super) fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    community_id: i64,
    chat_id: i64,
    on_done: Rc<dyn Fn(String)>,
) {
    let (frame, dialog) = Frame::in_dialog(store, community_id, &gettext("Add Chat"), false);
    dialog.set_content_height(420);
    let shown = frame.clone();
    add_page(&frame, community_id, chat_id, move |text| {
        shown.close();
        on_done(text);
    });
    dialog.present(Some(parent));
}

/// `on_added` gets what happened: the chat is in, or the admins were asked.
fn add_page(
    frame: &Frame,
    community_id: i64,
    chat_id: i64,
    on_added: impl Fn(String) + Clone + 'static,
) {
    let chat = adw::PreferencesGroup::new();
    chat.add(&chat_row(frame, chat_id, &about_of(frame, chat_id)));
    let visibility = visibility();
    let page = adw::PreferencesPage::new();
    page.add(&chat);
    page.add(&visibility.group);

    let add = main_button(&gettext("Add"));
    let shown = frame.clone();
    add.connect_clicked(move |button| {
        let is_hidden = !visibility.is_first();
        button.set_sensitive(false);
        let (button, frame, on_added) = (button.clone(), shown.clone(), on_added.clone());
        relm4::spawn_local(async move {
            let request =
                functions::add_community_chat(community_id, chat_id, is_hidden, client_id());
            let text = match call(request).await {
                Ok(()) => gettext("The chat was added to the community"),
                Err(error) if is_request(&error) => {
                    gettext("The community's admins got a request to add it")
                }
                Err(error) => {
                    button.set_sensitive(true);
                    frame.toast(&explain(&error));
                    return;
                }
            };
            let _ = load(&frame.store, community_id).await;
            frame.back_to_start();
            frame.toast(&text);
            on_added(text);
        });
    });
    frame.push(&gettext("Add Chat"), &page, Some(&add));
}

/// Someone who may not add chats sends a request instead, which Telegram reports as an error.
fn is_request(error: &TdError) -> bool {
    matches!(error, TdError::Other { message, .. } if message == "COMMUNITY_REQUEST_CREATED")
}

pub(super) fn explain(error: &TdError) -> String {
    match error {
        TdError::Other { message, .. } if message == "COMMUNITY_PEERS_TOO_MUCH" => {
            gettext("The community has as many chats as it can hold")
        }
        error => error.to_string(),
    }
}
