//! The dialog that makes a member an administrator, or changes what one may do.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatMemberStatus;
use tdlib_rs::functions;
use tdlib_rs::types::{
    ChatAdministratorRights, ChatMember, ChatMemberStatusAdministrator, ChatMemberStatusMember,
};

use super::load::{id_of, sender_of, tile};
use super::rights::{self, AdminRight};
use super::{Group, own_place, transfer};
use crate::components::chat_tile::{ChatTile, TileLayout};
use crate::components::widgets::{ask_before_discarding, confirm};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

const WIDTH: i32 = 420;
const TAG_MAX: i32 = 16;
pub(super) const PERSON: TileLayout = TileLayout {
    avatar_size: 48,
    row_spacing: 2,
    has_subtitle: true,
    is_heading: true,
    has_online_dot: true,
};

struct Editor {
    group: Group,
    member_id: i64,
    rights: RefCell<ChatAdministratorRights>,
    tag: adw::EntryRow,
    saved_tag: String,
    save: gtk::Button,
    is_saving: Cell<bool>,
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
}

/// `on_saved` runs once Telegram took the change.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    group: Group,
    member: &ChatMember,
    on_saved: impl Fn() + 'static,
) {
    let member_id = id_of(&member.member_id);
    let place = own_place(&store.borrow(), group);
    let (Some((own, _)), Some(person)) = (place, tile(store, member_id)) else {
        return;
    };
    let current = match &member.status {
        ChatMemberStatus::Administrator(admin) => Some(admin.rights.clone()),
        _ => None,
    };
    let is_admin = current.is_some();

    let save = gtk::Button::builder()
        .label(if is_admin {
            gettext("Save")
        } else {
            gettext("Promote")
        })
        .css_classes(["suggested-action"])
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
        .title(gettext("Admin Rights"))
        .content_width(WIDTH)
        .content_height(640)
        .child(&view)
        .build();

    let editor = Rc::new(Editor {
        group,
        member_id,
        rights: RefCell::new(current.unwrap_or_else(|| rights::suggested(group, &own))),
        tag: adw::EntryRow::builder()
            .title(gettext("Custom Title"))
            .max_length(TAG_MAX)
            .text(&member.tag)
            .build(),
        saved_tag: member.tag.clone(),
        save,
        is_saving: Cell::default(),
        dialog,
        toasts,
    });

    let weak = Rc::downgrade(&editor);
    let first = editor.typed();
    ask_before_discarding(&editor.dialog, move || {
        weak.upgrade().is_some_and(|editor| editor.typed() != first)
    });

    page.add(&person_group(&person));
    // An administrator of a basic group has every right.
    if !group.is_basic() {
        page.add(&editor.rights_group(&own));
    }
    if !group.is_channel {
        let titles = adw::PreferencesGroup::builder()
            .description(gettext("A title that members will see instead of “admin”."))
            .build();
        titles.add(&editor.tag);
        page.add(&titles);
    }

    let on_saved: Rc<dyn Fn()> = Rc::new(on_saved);
    if is_admin {
        let actions = editor.dismiss_group(&person.title, on_saved.clone());
        if transfer::is_offered(&store.borrow(), &own, member_id) {
            let chat = store.borrow().chats.get(&group.chat_id).cloned();
            let title = chat.map(|chat| chat.title).unwrap_or_default();
            let row = editor.transfer_row((title, person.title.clone()), on_saved.clone());
            actions.add(&row);
        }
        page.add(&actions);
    }
    let weak = Rc::downgrade(&editor);
    editor.save.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            let status = ChatMemberStatus::Administrator(ChatMemberStatusAdministrator {
                can_be_edited: true,
                rights: editor.rights.borrow().clone(),
            });
            editor.set(status, on_saved.clone());
        }
    });
    // The handlers hold the editor weakly; the dialog keeps it until it closes.
    let owned = RefCell::new(Some(editor.clone()));
    editor.dialog.connect_closed(move |_| drop(owned.take()));
    editor.dialog.present(Some(parent));
}

pub(super) fn person_group(
    person: &crate::components::chat_tile::ChatTileData,
) -> adw::PreferencesGroup {
    let shown = ChatTile::new(PERSON);
    shown.bind(person);
    let group = adw::PreferencesGroup::new();
    group.add(&shown.root);
    group
}

impl Editor {
    fn typed(&self) -> (ChatAdministratorRights, String) {
        (self.rights.borrow().clone(), self.tag.text().into())
    }

    fn rights_group(self: &Rc<Self>, own: &ChatMemberStatus) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettext("What Can This Admin Do?"))
            .build();
        for right in rights::admin_rights(self.group) {
            group.add(&self.switch(right, rights::can_grant(own, right)));
        }
        group
    }

    fn switch(self: &Rc<Self>, right: &'static AdminRight, can_change: bool) -> adw::SwitchRow {
        let row = adw::SwitchRow::builder()
            .title((right.label)())
            .use_markup(false)
            .active(right.is_on(&self.rights.borrow()))
            .sensitive(can_change)
            .build();
        let editor = Rc::downgrade(self);
        row.connect_active_notify(move |row| {
            if let Some(editor) = editor.upgrade() {
                *(right.flag)(&mut editor.rights.borrow_mut()) = row.is_active();
            }
        });
        row
    }

    fn dismiss_group(self: &Rc<Self>, name: &str, on_saved: Rc<dyn Fn()>) -> adw::PreferencesGroup {
        let dismiss = adw::ButtonRow::builder()
            .title(gettext("Dismiss Admin"))
            .build();
        dismiss.add_css_class("destructive-action");
        let editor = Rc::downgrade(self);
        let body = gettext("{name} will stay as a member without these rights.");
        let body = body.replace("{name}", name);
        dismiss.connect_activated(move |row| {
            let (editor, on_saved) = (editor.clone(), on_saved.clone());
            confirm(
                row,
                &gettext("Dismiss Admin?"),
                &body,
                &gettext("_Dismiss"),
                move || {
                    if let Some(editor) = editor.upgrade() {
                        let status = ChatMemberStatus::Member(ChatMemberStatusMember::default());
                        editor.set(status, on_saved.clone());
                    }
                },
            );
        });
        let group = adw::PreferencesGroup::new();
        group.add(&dismiss);
        group
    }

    fn transfer_row(
        self: &Rc<Self>,
        (title, name): (String, String),
        on_saved: Rc<dyn Fn()>,
    ) -> adw::ButtonRow {
        let row = adw::ButtonRow::builder()
            .title(transfer::label(self.group))
            .build();
        let editor = Rc::downgrade(self);
        row.connect_activated(move |row| {
            let Some(shown) = editor.upgrade() else {
                return;
            };
            let (failed, done, on_saved) = (editor.clone(), editor.clone(), on_saved.clone());
            transfer::ask(
                row,
                shown.group,
                shown.member_id,
                (&title, &name),
                move |error| {
                    if let Some(editor) = failed.upgrade() {
                        editor.toast(error);
                    }
                },
                move || {
                    if let Some(editor) = done.upgrade() {
                        editor.dialog.force_close();
                    }
                    on_saved();
                },
            );
        });
        row
    }

    fn toast(&self, error: &TdError) {
        let toast = adw::Toast::builder()
            .title(error.to_string())
            .use_markup(false)
            .build();
        self.toasts.add_toast(toast);
    }

    fn set(self: &Rc<Self>, status: ChatMemberStatus, on_saved: Rc<dyn Fn()>) {
        if self.is_saving.replace(true) {
            return;
        }
        self.save.set_sensitive(false);
        let editor = self.clone();
        relm4::spawn_local(async move {
            let result = editor.send(status).await;
            editor.is_saving.set(false);
            editor.save.set_sensitive(true);
            match result {
                Ok(()) => {
                    editor.dialog.force_close();
                    on_saved();
                }
                Err(error) => editor.toast(&error),
            }
        });
    }

    async fn send(&self, status: ChatMemberStatus) -> Result<(), TdError> {
        let is_admin = matches!(status, ChatMemberStatus::Administrator(_));
        let request = functions::set_chat_member_status(
            self.group.chat_id,
            sender_of(self.member_id),
            status,
            client_id(),
        );
        call(request).await?;

        let tag = self.tag.text().trim().to_owned();
        if is_admin && !self.group.is_channel && tag != self.saved_tag {
            let request = functions::set_chat_member_tag(
                self.group.chat_id,
                self.member_id,
                tag,
                client_id(),
            );
            call(request).await?;
        }
        Ok(())
    }
}
