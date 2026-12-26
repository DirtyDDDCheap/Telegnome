//! The links that share a folder's groups and channels.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{ChatFolderInviteLink, ChatFolderInviteLinks, Chats};
use tdlib_rs::functions;
use tdlib_rs::types;

use super::{Editor, chat_picker, draft};
use crate::components::widgets::confirm;
use crate::components::widgets::icon_button;
use crate::libs::tdlib::{self, TdError, call};

#[derive(Clone)]
pub struct Links {
    editor: Weak<Editor>,
    folder_id: i32,
    group: adw::PreferencesGroup,
    shown: Rc<RefCell<Vec<gtk::Widget>>>,
}

impl Links {
    pub fn new(editor: &Rc<Editor>, folder_id: i32) -> Self {
        let this = Self {
            editor: Rc::downgrade(editor),
            folder_id,
            group: adw::PreferencesGroup::builder()
                .title(gettext("Invite Links"))
                .description(gettext(
                    "Share access to some of this folder's groups and channels with others.",
                ))
                .build(),
            shown: Rc::default(),
        };
        this.show(&[]);
        // Folders without links are the most, and asking for theirs is an error for some.
        if editor.saved.is_shareable {
            this.reload();
        }
        this
    }

    pub fn widget(&self) -> &adw::PreferencesGroup {
        &self.group
    }

    fn toast(&self, text: &str) {
        if let Some(editor) = self.editor.upgrade() {
            editor.toast(text);
        }
    }

    fn reload(&self) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request =
                functions::get_chat_folder_invite_links(this.folder_id, tdlib::client_id());
            match call(request).await {
                Ok(ChatFolderInviteLinks::ChatFolderInviteLinks(links)) => {
                    this.show(&links.invite_links);
                }
                Err(error) => this.toast(&error.to_string()),
            }
        });
    }

    /// The rows hold this list and it holds them, so a closing dialog has to part them.
    pub fn clear(&self) {
        for row in self.shown.take() {
            self.group.remove(&row);
        }
    }

    fn show(&self, links: &[types::ChatFolderInviteLink]) {
        self.clear();
        let add = adw::ButtonRow::builder()
            .title(gettext("Create a New Link"))
            .start_icon_name("list-add-symbolic")
            .build();
        let this = self.clone();
        add.connect_activated(move |row| this.pick_chats(row, None));

        let rows = links.iter().map(|link| self.link_row(link).upcast());
        let rows: Vec<gtk::Widget> = rows.chain([add.upcast()]).collect();
        for row in &rows {
            self.group.add(row);
        }
        self.shown.replace(rows);
    }

    fn link_row(&self, link: &types::ChatFolderInviteLink) -> adw::ActionRow {
        let count = link.chat_ids.len();
        let chats = ngettext(
            "includes {count} chat",
            "includes {count} chats",
            u32::try_from(count).unwrap_or(u32::MAX),
        );
        let title = if link.name.is_empty() {
            link.invite_link.trim_start_matches("https://")
        } else {
            &link.name
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .title_lines(1)
            .subtitle(chats.replace("{count}", &count.to_string()))
            .activatable(true)
            .build();
        let (this, edited) = (self.clone(), link.clone());
        row.connect_activated(move |row| this.pick_chats(row, Some(edited.clone())));

        let copy = icon_button("ggram-copy-symbolic", &gettext("Copy Link"));
        let (this, url) = (self.clone(), link.invite_link.clone());
        copy.connect_clicked(move |button| {
            button.clipboard().set_text(&url);
            this.toast(&gettext("Link copied"));
        });

        let delete = icon_button("ggram-delete-symbolic", &gettext("Delete Link"));
        let (this, url) = (self.clone(), link.invite_link.clone());
        delete.connect_clicked(move |button| {
            let (this, url) = (this.clone(), url.clone());
            confirm(
                button,
                &gettext("Delete Link?"),
                &gettext("Are you sure you want to revoke and delete this invite link?"),
                &gettext("_Delete"),
                move || this.delete(url.clone()),
            );
        });

        row.add_suffix(&copy);
        row.add_suffix(&delete);
        row
    }

    fn delete(&self, url: String) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let client_id = tdlib::client_id();
            let request = functions::delete_chat_folder_invite_link(this.folder_id, url, client_id);
            match call(request).await {
                Ok(()) => this.reload(),
                Err(error) => this.toast(&error.to_string()),
            }
        });
    }

    /// Picks what `link` shares, or a new link if there is none.
    fn pick_chats(
        &self,
        parent: &impl IsA<gtk::Widget>,
        link: Option<types::ChatFolderInviteLink>,
    ) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        if !draft::can_have_links(&editor.draft.borrow()) {
            return self.toast(&gettext(
                "You can’t share folders which include or exclude specific chat types like 'Groups', 'Contacts', etc.",
            ));
        }
        if editor.is_changed() {
            return self.toast(&gettext("Save the folder before sharing it"));
        }

        let (this, parent) = (self.clone(), parent.clone().upcast::<gtk::Widget>());
        relm4::spawn_local(async move {
            let client_id = tdlib::client_id();
            let request =
                functions::get_chats_for_chat_folder_invite_link(this.folder_id, client_id);
            let among = match call(request).await {
                Ok(Chats::Chats(chats)) => chats.chat_ids,
                Err(error) => return this.toast(&error.to_string()),
            };
            if among.is_empty() {
                return this.toast(&gettext("This folder has no chats that you can share"));
            }

            let request = chat_picker::Request {
                title: gettext("Share Folder"),
                picked: match &link {
                    Some(link) => link.chat_ids.clone(),
                    None => among.clone(),
                },
                among: Some(among),
                limit: usize::MAX,
            };
            chat_picker::present(&parent, &editor.store, request, move |chat_ids| {
                this.save(link.clone(), chat_ids);
            });
        });
    }

    fn save(&self, link: Option<types::ChatFolderInviteLink>, chat_ids: Vec<i64>) {
        if chat_ids.is_empty() {
            return self.toast(&gettext("A link has to share at least one chat"));
        }

        let this = self.clone();
        relm4::spawn_local(async move {
            let is_new = link.is_none();
            match save(this.folder_id, link, chat_ids).await {
                Ok(link) => {
                    if is_new {
                        this.group.clipboard().set_text(&link.invite_link);
                        this.toast(&gettext("Link copied"));
                    }
                    this.reload();
                }
                Err(error) => this.toast(&error.to_string()),
            }
        });
    }
}

async fn save(
    folder_id: i32,
    link: Option<types::ChatFolderInviteLink>,
    chat_ids: Vec<i64>,
) -> Result<types::ChatFolderInviteLink, TdError> {
    let client_id = tdlib::client_id();
    let ChatFolderInviteLink::ChatFolderInviteLink(link) = match link {
        Some(types::ChatFolderInviteLink {
            invite_link, name, ..
        }) => {
            let request = functions::edit_chat_folder_invite_link(
                folder_id,
                invite_link,
                name,
                chat_ids,
                client_id,
            );
            call(request).await?
        }
        None => {
            let name = String::new();
            let request =
                functions::create_chat_folder_invite_link(folder_id, name, chat_ids, client_id);
            call(request).await?
        }
    };
    Ok(link)
}
