//! What the admins of a community can change about it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{InputChatPhoto, InputFile};
use tdlib_rs::functions;
use tdlib_rs::types::{CommunityPermissions, InputChatPhotoStatic, InputFileLocal};

use super::frame::Frame;
use super::rows::{Choice, chat_row, page_row};
use super::{add_chat, admins, load, removed, requests};
use crate::components::chat_tile::bind_avatar;
use crate::components::crop;
use crate::components::widgets::{confirm, icon_button};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::libs::textures;
use crate::modules::communities::{self, Powers};
use crate::modules::store::SharedStore;

const AVATAR_SIZE: i32 = 96;
const NAME_MAX: i32 = 128;

/// Each change is sent at once, so there is nothing to save at the end.
struct Editor {
    frame: Frame,
    powers: Powers,
    page: adw::PreferencesPage,
    avatar: adw::Avatar,
    remove_photo: gtk::Button,
    /// The groups with numbers and chats, which are made anew after a change.
    lists: RefCell<Vec<adw::PreferencesGroup>>,
}

pub fn present(parent: &impl IsA<gtk::Widget>, store: &SharedStore, community_id: i64) {
    let title = gettext("Edit Community");
    let (frame, dialog) = Frame::in_dialog(store, community_id, &title, true);
    let editor = Rc::new(Editor {
        powers: frame.powers(),
        frame,
        page: adw::PreferencesPage::new(),
        avatar: adw::Avatar::builder()
            .size(AVATAR_SIZE)
            .show_initials(true)
            .halign(gtk::Align::Center)
            .build(),
        remove_photo: gtk::Button::builder()
            .label(gettext("Remove Photo"))
            .css_classes(["flat", "destructive-action"])
            .build(),
        lists: RefCell::default(),
    });
    editor.show_photo();
    if editor.powers.can_change_info {
        editor.page.add(&editor.photo_group());
        editor.page.add(&editor.name_group());
    }
    if editor.powers.can_ban {
        editor.page.add(&editor.permission_group());
    }
    editor.show_lists();
    editor.frame.push(&title, &editor.page, None);

    if let Some(navigation) = editor.frame.navigation() {
        // Other pages change the numbers.
        let editor = Rc::downgrade(&editor);
        navigation.connect_popped(move |_, _| {
            if let Some(editor) = editor.upgrade() {
                editor.reload();
            }
        });
    }
    let kept = RefCell::new(Some(editor.clone()));
    dialog.connect_closed(move |_| drop(kept.take()));
    dialog.present(Some(parent));
    editor.reload();
}

impl Editor {
    fn reload(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            match load(&this.frame.store, this.frame.community_id).await {
                Ok(()) => this.show_lists(),
                Err(error) => this.frame.toast(&error.to_string()),
            }
        });
    }

    fn run(self: &Rc<Self>, request: impl Future<Output = Result<(), TdError>> + 'static) {
        let this = self.clone();
        relm4::spawn_local(async move {
            if let Err(error) = request.await {
                this.frame.toast(&error.to_string());
            }
            this.show_photo();
            this.reload();
        });
    }

    fn show_photo(&self) {
        let store = self.frame.store.borrow();
        let Some(community) = store.communities.get(self.frame.community_id) else {
            return;
        };
        let photo = community.photo.as_ref().map(|photo| &photo.small);
        bind_avatar(&self.avatar, &Rc::default(), &community.name, photo, None);
        self.remove_photo.set_visible(photo.is_some());
    }

    fn photo_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let change = gtk::Button::builder()
            .label(gettext("Change Photo"))
            .css_classes(["flat"])
            .build();
        let editor = Rc::downgrade(self);
        change.connect_clicked(move |_| {
            if let Some(editor) = editor.upgrade() {
                editor.pick_photo();
            }
        });
        let editor = Rc::downgrade(self);
        self.remove_photo.connect_clicked(move |_| {
            if let Some(editor) = editor.upgrade() {
                editor.run(send_photo(editor.frame.community_id, None));
            }
        });
        let buttons = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(6)
            .margin_top(8)
            .build();
        buttons.append(&change);
        buttons.append(&self.remove_photo);
        let group = adw::PreferencesGroup::new();
        group.add(&self.avatar);
        group.add(&buttons);
        group
    }

    fn pick_photo(self: &Rc<Self>) {
        let editor = self.clone();
        crop::pick_profile_photo(&self.avatar, move |path| {
            let Some(path) = path else {
                editor.frame.toast(&gettext("Could not open the image"));
                return;
            };
            let side = 2 * AVATAR_SIZE;
            let shown = textures::decode_file(path.to_string_lossy().into_owned(), (side, side));
            let editor = editor.clone();
            relm4::spawn_local(async move {
                editor.avatar.set_custom_image(shown.await.as_ref());
                editor.run(send_photo(editor.frame.community_id, Some(path)));
            });
        });
    }

    fn name_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let name = adw::EntryRow::builder()
            .title(gettext("Community Name"))
            .max_length(NAME_MAX)
            .build();
        let id = self.frame.community_id;
        if let Some(community) = self.frame.store.borrow().communities.get(id) {
            name.set_text(&community.name);
        }
        name.set_show_apply_button(true);
        let editor = Rc::downgrade(self);
        name.connect_apply(move |name| {
            let text = name.text().trim().to_owned();
            if let Some(editor) = editor.upgrade().filter(|_| !text.is_empty()) {
                editor.run(call(functions::set_community_name(id, text, client_id())));
            }
        });
        let group = adw::PreferencesGroup::new();
        group.add(&name);
        group
    }

    fn permission_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let id = self.frame.community_id;
        let can_everyone_add = {
            let store = self.frame.store.borrow();
            let community = store.communities.get(id);
            community.is_some_and(|community| community.permissions.can_edit_chat_list)
        };
        let choice = Choice::new(
            &gettext("Who Can Add Chats"),
            [
                (
                    gettext("All Members"),
                    gettext("Allow members to add their groups and channels to the community."),
                ),
                (
                    gettext("Only Admins"),
                    gettext("Chats suggested by community members require admin approval."),
                ),
            ],
            can_everyone_add,
        );
        let editor = Rc::downgrade(self);
        choice.connect_changed(move |can_edit_chat_list| {
            if let Some(editor) = editor.upgrade() {
                let permissions = CommunityPermissions { can_edit_chat_list };
                editor.run(call(functions::set_community_permissions(
                    id,
                    permissions,
                    client_id(),
                )));
            }
        });
        choice.group
    }

    fn show_lists(self: &Rc<Self>) {
        for group in self.lists.take() {
            self.page.remove(&group);
        }
        let mut groups = vec![self.people_group(), self.chats_group()];
        if self.powers.is_owner {
            groups.push(self.delete_group());
        }
        for group in &groups {
            self.page.add(group);
        }
        self.lists.replace(groups);
    }

    fn people_group(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let info = self.frame.info();
        let count =
            |of: fn(&tdlib_rs::types::CommunityFullInfo) -> i32| info.as_ref().map_or(0, of);
        let row = |title: &str, icon: &str, count: i32, open: fn(&Frame)| {
            let frame = self.frame.clone();
            page_row(title, icon, count, move || open(&frame))
        };
        group.add(&row(
            &gettext("Administrators"),
            "ggram-star-symbolic",
            count(|info| info.administrator_count),
            admins::open,
        ));
        if self.powers.can_edit_chats {
            group.add(&row(
                &gettext("Pending Requests"),
                "ggram-person-add-symbolic",
                count(|info| info.add_chat_request_count),
                requests::open,
            ));
        }
        if self.powers.can_ban {
            group.add(&row(
                &gettext("Removed Users"),
                "ggram-delete-symbolic",
                count(|info| info.banned_count),
                removed::open,
            ));
        }
        group
    }

    fn chats_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettext("Chats"))
            .build();
        if self.powers.can_add_chats {
            let add = icon_button("list-add-symbolic", &gettext("Add a Chat"));
            let editor = Rc::downgrade(self);
            add.connect_clicked(move |button| {
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                let (store, id) = (editor.frame.store.clone(), editor.frame.community_id);
                add_chat(button, &store, id, move |text| {
                    editor.frame.toast(&text);
                    editor.reload();
                });
            });
            group.set_header_suffix(Some(&add));
        }
        for chat in self.frame.info().into_iter().flat_map(|info| info.chats) {
            let mut about = {
                let store = self.frame.store.borrow();
                let known = store.chats.get(&chat.chat_id);
                known.map_or_else(String::new, |known| store.chat_subtitle(known))
            };
            if chat.is_hidden {
                about = format!("{about}\n{}", gettext("Hidden"));
            }
            let row = chat_row(&self.frame, chat.chat_id, about.trim());
            if self.powers.can_edit_chats {
                let remove = icon_button("ggram-close-symbolic", &gettext("Remove from Community"));
                let (editor, chat_id) = (Rc::downgrade(self), chat.chat_id);
                remove.connect_clicked(move |button| {
                    let editor = editor.clone();
                    confirm(
                        button,
                        &gettext("Remove from Community?"),
                        &gettext("Remove this chat from the community?"),
                        &gettext("_Remove"),
                        move || {
                            if let Some(editor) = editor.upgrade() {
                                let id = editor.frame.community_id;
                                editor.run(communities::remove_chat(id, chat_id));
                            }
                        },
                    );
                });
                row.add_suffix(&remove);
            }
            group.add(&row);
        }
        group
    }

    fn delete_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        let delete = adw::ButtonRow::builder()
            .title(gettext("Delete Community"))
            .build();
        delete.add_css_class("destructive-action");
        let editor = Rc::downgrade(self);
        delete.connect_activated(move |button| {
            let editor = editor.clone();
            confirm(
                button,
                &gettext("Delete Community?"),
                &gettext("Are you sure you want to delete this community? This cannot be undone."),
                &gettext("_Delete"),
                move || {
                    if let Some(editor) = editor.upgrade() {
                        editor.delete();
                    }
                },
            );
        });
        let group = adw::PreferencesGroup::new();
        group.add(&delete);
        group
    }

    fn delete(self: Rc<Self>) {
        relm4::spawn_local(async move {
            let id = self.frame.community_id;
            match call(functions::delete_community(id, client_id())).await {
                Ok(()) => self.frame.close(),
                Err(error) => self.frame.toast(&error.to_string()),
            }
        });
    }
}

async fn send_photo(community_id: i64, path: Option<PathBuf>) -> Result<(), TdError> {
    let photo = path.map(|path| {
        InputChatPhoto::Static(InputChatPhotoStatic {
            photo: InputFile::Local(InputFileLocal {
                path: path.to_string_lossy().into_owned(),
            }),
        })
    });
    call(functions::set_community_photo(
        community_id,
        photo,
        client_id(),
    ))
    .await
}
