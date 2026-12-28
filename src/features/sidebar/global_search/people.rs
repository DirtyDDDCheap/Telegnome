//! Saved Messages and the people the user writes to most, in a row above the chats found before.

use gettextrs::gettext;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{adw, gtk};

use crate::components::chat_tile::{ChatTileData, bind_avatar};
use crate::components::widgets::{MenuEntry, add_context_menu, fill_menu};
use crate::modules::identity::Special;
use crate::modules::store::Store;

const PHOTO: i32 = 48;
const TILE: i32 = 76;

pub struct People {
    pub root: gtk::ScrolledWindow,
    row: gtk::Box,
    on_pick: Rc<dyn Fn(i64)>,
}

impl People {
    /// `on_pick` gets the user's id, which is the chat's id too.
    pub fn new(on_pick: impl Fn(i64) + 'static) -> Self {
        let row = gtk::Box::builder().css_classes(["search-people"]).build();
        let root = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::External)
            .child(&row)
            .build();
        Self {
            root,
            row,
            on_pick: Rc::new(on_pick),
        }
    }

    pub fn show(&self, store: &Store, ids: &[i64]) {
        while let Some(tile) = self.row.first_child() {
            self.row.remove(&tile);
        }
        self.row.append(&self.saved_messages(store));
        for chat in ids.iter().filter_map(|id| store.chats.get(id)) {
            if store.special(chat).is_some() {
                continue;
            }
            let badge = (chat.unread_count > 0).then(|| {
                gtk::Label::builder()
                    .label(chat.unread_count.to_string())
                    .css_classes(if store.is_muted(chat) {
                        &["unread-badge", "muted"][..]
                    } else {
                        &["unread-badge"][..]
                    })
                    .build()
            });
            let data = ChatTileData::from_chat(store, chat, true);
            // The whole name wouldn't fit.
            let user = store.users.get(&chat.id);
            let name = user.map_or(&data.title, |user| &user.first_name);
            let tile = self.tile(chat.id, &data, name, badge);
            let menu = gio::Menu::new();
            fill_menu(
                &menu,
                &[MenuEntry {
                    label: gettext("Remove From Suggestions"),
                    action: "found.forget-person",
                    target: Some(chat.id.into()),
                }],
            );
            add_context_menu(&tile, &menu);
            self.row.append(&tile);
        }
        self.root.hadjustment().set_value(0.0);
    }

    fn saved_messages(&self, store: &Store) -> gtk::Button {
        let data = ChatTileData {
            title: Special::SavedMessages.name(),
            special: Some(Special::SavedMessages),
            ..ChatTileData::default()
        };
        self.tile(store.my_id(), &data, &gettext("Saved"), None)
    }

    fn tile(
        &self,
        id: i64,
        data: &ChatTileData,
        name: &str,
        badge: Option<gtk::Label>,
    ) -> gtk::Button {
        let avatar = adw::Avatar::builder().size(PHOTO).build();
        bind_avatar(
            &avatar,
            &Rc::default(),
            &data.title,
            data.photo.as_ref(),
            data.special,
        );
        let photo = gtk::Overlay::builder()
            .child(&avatar)
            .halign(gtk::Align::Center)
            .build();
        if data.is_online {
            photo.add_overlay(
                &gtk::Box::builder()
                    .css_classes(["online-dot"])
                    .halign(gtk::Align::End)
                    .valign(gtk::Align::End)
                    .build(),
            );
        }
        if let Some(badge) = badge {
            badge.set_halign(gtk::Align::End);
            badge.set_valign(gtk::Align::Start);
            photo.add_overlay(&badge);
        }

        let name = gtk::Label::builder()
            .label(name)
            .css_classes(["caption"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        column.append(&photo);
        column.append(&name);

        let button = gtk::Button::builder()
            .css_classes(["flat"])
            .tooltip_text(&data.title)
            .width_request(TILE)
            .child(&column)
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&data.title)]);
        let on_pick = self.on_pick.clone();
        button.connect_clicked(move |_| on_pick(id));
        button
    }
}
