//! The people who wait to be let into a group or channel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatJoinRequests;
use tdlib_rs::functions;
use tdlib_rs::types::ChatJoinRequest;

use super::row::{add_more_row, person_row};
use crate::components::widgets::icon_button;
use crate::features::members::{Frame, Group};
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};
use crate::modules::store::SharedStore;

const PAGE_SIZE: i32 = 50;

struct Requests {
    frame: Frame,
    /// Empty for the requests by all links.
    link: String,
    stack: gtk::Stack,
    group: adw::PreferencesGroup,
    count: Cell<usize>,
    last: RefCell<Option<ChatJoinRequest>>,
}

/// A dialog of its own, for the bar in the chat.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    group: Group,
    on_person: impl Fn(i64) + 'static,
) {
    let navigation = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    let dialog = adw::Dialog::builder()
        .title(gettext("Join Requests"))
        .content_width(420)
        .content_height(560)
        .child(&toasts)
        .build();
    let closed = dialog.downgrade();
    let frame = Frame::new(store, group, &navigation, &toasts, move |id| {
        if let Some(dialog) = closed.upgrade() {
            dialog.close();
        }
        on_person(id);
    });
    open(&frame, "");
    dialog.present(Some(parent));
}

pub fn open(frame: &Frame, link: &str) {
    let group = adw::PreferencesGroup::new();
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let empty = adw::StatusPage::builder()
        .icon_name("ggram-person-add-symbolic")
        .title(gettext("No Join Requests"))
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&adw::Spinner::new(), Some("loading"));
    stack.add_named(&page, Some("list"));
    stack.add_named(&empty, Some("empty"));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&stack));

    let requests = Rc::new(Requests {
        frame: frame.clone(),
        link: link.to_owned(),
        stack,
        group,
        count: Cell::default(),
        last: RefCell::default(),
    });
    requests.load();
    frame.push(&adw::NavigationPage::new(&view, &gettext("Join Requests")));
}

impl Requests {
    fn load(self: &Rc<Self>) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_chat_join_requests(
                this.frame.group.chat_id,
                this.link.clone(),
                String::new(),
                this.last.borrow().clone(),
                PAGE_SIZE,
                client_id(),
            );
            let requests = match call(request).await {
                Ok(ChatJoinRequests::ChatJoinRequests(found)) => found.requests,
                Err(error) => {
                    this.frame.toast(&error.to_string());
                    Vec::new()
                }
            };
            for request in &requests {
                this.frame.know(request.user_id).await;
                this.group.add(&this.row(request));
            }
            this.count.set(this.count.get() + requests.len());
            if requests.len() == PAGE_SIZE as usize {
                let weak = Rc::downgrade(&this);
                add_more_row(&this.group, move || {
                    if let Some(this) = weak.upgrade() {
                        this.load();
                    }
                });
            }
            if let Some(last) = requests.last() {
                this.last.replace(Some(last.clone()));
            }
            this.show_state();
        });
    }

    fn show_state(&self) {
        let name = if self.count.get() == 0 {
            "empty"
        } else {
            "list"
        };
        self.stack.set_visible_child_name(name);
    }

    fn row(self: &Rc<Self>, request: &ChatJoinRequest) -> adw::ActionRow {
        let about = if request.bio.is_empty() {
            format!(
                "{}, {}",
                format::format_day(request.date),
                format::format_time(request.date)
            )
        } else {
            request.bio.clone()
        };
        let user_id = request.user_id;
        let row = person_row(&self.frame, user_id, &about);
        row.set_subtitle_lines(2);
        row.set_activatable(true);
        let frame = self.frame.clone();
        row.connect_activated(move |_| frame.open_person(user_id));

        let accept = if self.frame.group.is_channel {
            gettext("Add to Channel")
        } else {
            gettext("Add to Group")
        };
        let accept = icon_button("ggram-check-symbolic", &accept);
        accept.set_css_classes(&["circular", "suggested-action"]);
        let dismiss = icon_button("ggram-close-symbolic", &gettext("Dismiss"));
        dismiss.set_css_classes(&["circular"]);
        for (button, is_welcome) in [(&accept, true), (&dismiss, false)] {
            let (this, shown) = (Rc::downgrade(self), row.downgrade());
            button.connect_clicked(move |_| {
                if let (Some(this), Some(row)) = (this.upgrade(), shown.upgrade()) {
                    this.answer(row, user_id, is_welcome);
                }
            });
            row.add_suffix(button);
        }
        row
    }

    fn answer(self: Rc<Self>, row: adw::ActionRow, user_id: i64, is_welcome: bool) {
        row.set_sensitive(false);
        relm4::spawn_local(async move {
            let chat_id = self.frame.group.chat_id;
            let request =
                functions::process_chat_join_request(chat_id, user_id, is_welcome, client_id());
            match call(request).await {
                Ok(()) => {
                    self.group.remove(&row);
                    self.count.set(self.count.get().saturating_sub(1));
                    self.show_state();
                }
                Err(error) => {
                    row.set_sensitive(true);
                    self.frame.toast(&error.to_string());
                }
            }
        });
    }
}
