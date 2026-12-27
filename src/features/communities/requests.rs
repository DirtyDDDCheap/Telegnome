//! The chats that members want to have in the community.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::CommunityAddChatRequests;
use tdlib_rs::functions;
use tdlib_rs::types::CommunityAddChatRequest;

use super::add::explain;
use super::frame::Frame;
use super::load;
use super::rows::{Listing, chat_row};
use crate::components::widgets::{confirm, icon_button};
use crate::features::members;
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::SharedStore;

/// Communities hold far fewer chats, so all requests fit into one answer.
const REQUESTS_MAX: i32 = 100;

struct Requests {
    frame: Frame,
    listing: Listing,
    group: adw::PreferencesGroup,
    all: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
    total: Cell<i32>,
}

pub fn present(parent: &impl IsA<gtk::Widget>, store: &SharedStore, community_id: i64) {
    let title = gettext("Pending Requests");
    let (frame, dialog) = Frame::in_dialog(store, community_id, &title, false);
    open(&frame);
    dialog.present(Some(parent));
}

pub(super) fn open(frame: &Frame) {
    let listing = Listing::new("ggram-person-add-symbolic", &gettext("No Pending Requests"));
    let requests = Rc::new(Requests {
        frame: frame.clone(),
        listing,
        group: adw::PreferencesGroup::new(),
        all: adw::PreferencesGroup::new(),
        rows: RefCell::default(),
        total: Cell::default(),
    });
    requests.listing.page.add(&requests.group);
    requests.listing.page.add(&requests.all);
    requests.add_all_rows();
    requests.load();
    frame.push(&gettext("Pending Requests"), &requests.listing.root, None);
}

impl Requests {
    fn load(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_community_add_chat_requests(
                this.frame.community_id,
                String::new(),
                REQUESTS_MAX,
                client_id(),
            );
            let CommunityAddChatRequests::CommunityAddChatRequests(found) =
                match call(request).await {
                    Ok(found) => found,
                    Err(error) => {
                        this.frame.toast(&error.to_string());
                        this.show_state();
                        return;
                    }
                };
            this.total.set(found.total_count);
            for request in &found.requests {
                members::know_person(&this.frame.store, request.sender_user_id).await;
                let row = this.row(request);
                this.group.add(&row);
                this.rows.borrow_mut().push(row);
            }
            this.show_state();
        });
    }

    fn show_state(&self) {
        let count = self.rows.borrow().len();
        let total = self.total.get().max(count as i32);
        let title = ngettext(
            "{count} chat suggested for this community",
            "{count} chats suggested for this community",
            total as u32,
        );
        self.group
            .set_title(&title.replace("{count}", &total.to_string()));
        self.all.set_visible(count > 1);
        self.listing.show(count == 0);
    }

    fn row(self: &Rc<Self>, request: &CommunityAddChatRequest) -> adw::ActionRow {
        let sender = members::sender_of(request.sender_user_id);
        let name = self.frame.store.borrow().sender_name(&sender);
        let mut about = gettext("Suggested by {name}").replace("{name}", &name);
        if request.is_hidden {
            about = format!("{about}\n{}", gettext("Visible only to its members"));
        }
        let row = chat_row(&self.frame, request.chat_id, &about);
        let add = icon_button("ggram-check-symbolic", &gettext("Add"));
        add.set_css_classes(&["circular", "suggested-action"]);
        let decline = icon_button("ggram-close-symbolic", &gettext("Decline"));
        decline.set_css_classes(&["circular"]);
        let chat_id = request.chat_id;
        for (button, is_welcome) in [(&add, true), (&decline, false)] {
            let (this, shown) = (Rc::downgrade(self), row.downgrade());
            button.connect_clicked(move |_| {
                if let (Some(this), Some(row)) = (this.upgrade(), shown.upgrade()) {
                    this.answer(row, chat_id, is_welcome);
                }
            });
            row.add_suffix(button);
        }
        row
    }

    fn answer(self: Rc<Self>, row: adw::ActionRow, chat_id: i64, is_welcome: bool) {
        row.set_sensitive(false);
        relm4::spawn_local(async move {
            let id = self.frame.community_id;
            let request =
                functions::process_community_add_chat_request(id, chat_id, is_welcome, client_id());
            match call(request).await {
                Ok(()) => {
                    self.group.remove(&row);
                    self.rows.borrow_mut().retain(|shown| *shown != row);
                    self.total.set(self.total.get() - 1);
                    self.show_state();
                    let _ = load(&self.frame.store, id).await;
                }
                Err(error) => {
                    row.set_sensitive(true);
                    self.frame.toast(&explain(&error));
                }
            }
        });
    }

    fn add_all_rows(self: &Rc<Self>) {
        let add = adw::ButtonRow::builder().title(gettext("Add All")).build();
        let decline = adw::ButtonRow::builder()
            .title(gettext("Decline All"))
            .build();
        decline.add_css_class("destructive-action");
        self.all.add(&add);
        self.all.add(&decline);
        let this = Rc::downgrade(self);
        add.connect_activated(move |button| {
            let this = this.clone();
            super::ask(
                button,
                &gettext("Add All?"),
                &gettext("Add all suggested chats to the community?"),
                &gettext("_Add"),
                move || {
                    if let Some(this) = this.upgrade() {
                        this.answer_all(true);
                    }
                },
            );
        });
        let this = Rc::downgrade(self);
        decline.connect_activated(move |button| {
            let this = this.clone();
            confirm(
                button,
                &gettext("Decline All?"),
                &gettext("Decline all suggested chats?"),
                &gettext("_Decline"),
                move || {
                    if let Some(this) = this.upgrade() {
                        this.answer_all(false);
                    }
                },
            );
        });
    }

    fn answer_all(self: Rc<Self>, is_welcome: bool) {
        relm4::spawn_local(async move {
            let id = self.frame.community_id;
            let request =
                functions::process_community_add_chat_requests(id, is_welcome, client_id());
            if let Err(error) = call(request).await {
                self.frame.toast(&explain(&error));
                return;
            }
            for row in self.rows.take() {
                self.group.remove(&row);
            }
            self.total.set(0);
            self.show_state();
            let _ = load(&self.frame.store, id).await;
        });
    }
}
