//! The card above a chat that says how many people ask to be let in.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::gtk;

use crate::components::widgets::icon_button;
use crate::modules::store::Store;

#[derive(Default)]
struct State {
    shown: Option<(i64, i32)>,
    /// How many requests a chat had when the user closed its card; more of them bring it back.
    dismissed: HashMap<i64, i32>,
}

pub struct RequestBar {
    pub root: gtk::Box,
    label: gtk::Label,
    state: Rc<RefCell<State>>,
}

impl RequestBar {
    pub fn new(on_open: impl Fn() + 'static) -> Self {
        let label = gtk::Label::builder()
            .css_classes(["request-count"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let content = gtk::Box::builder()
            .spacing(8)
            .halign(gtk::Align::Center)
            .build();
        content.append(&gtk::Image::from_icon_name("ggram-person-add-symbolic"));
        content.append(&label);
        let open = gtk::Button::builder()
            .child(&content)
            .hexpand(true)
            .css_classes(["flat"])
            .build();
        open.connect_clicked(move |_| on_open());
        let hide = icon_button("ggram-close-symbolic", &gettext("Hide"));
        hide.set_valign(gtk::Align::Fill);

        let row = gtk::Box::builder()
            .css_classes(["player-bar", "player-row", "request-bar"])
            .build();
        row.append(&open);
        row.append(&hide);
        let root = gtk::Box::builder()
            .css_classes(["player-slot"])
            .visible(false)
            .build();
        root.append(&row);
        row.set_hexpand(true);

        let state = Rc::new(RefCell::new(State::default()));
        let (closed, slot) = (state.clone(), root.downgrade());
        hide.connect_clicked(move |_| {
            let mut state = closed.borrow_mut();
            if let Some((chat_id, count)) = state.shown {
                state.dismissed.insert(chat_id, count);
            }
            drop(state);
            if let Some(slot) = slot.upgrade() {
                slot.set_visible(false);
            }
        });
        Self { root, label, state }
    }

    /// `None` for a page without such a card, like the comments of a post.
    pub fn show(&self, store: &Store, chat_id: Option<i64>) {
        let waiting = chat_id.and_then(|id| {
            let chat = store.chats.get(&id)?;
            let requests = chat.pending_join_requests.as_ref()?;
            Some((id, requests.total_count)).filter(|(_, count)| *count > 0)
        });
        let mut state = self.state.borrow_mut();
        state.shown = waiting;
        let is_new = waiting
            .is_some_and(|(id, count)| state.dismissed.get(&id).is_none_or(|known| count > *known));
        drop(state);
        if let Some((_, count)) = waiting {
            let text = ngettext(
                "{count} join request",
                "{count} join requests",
                u32::try_from(count).unwrap_or_default(),
            );
            self.label
                .set_label(&text.replace("{count}", &count.to_string()));
        }
        self.root.set_visible(is_new);
    }
}
