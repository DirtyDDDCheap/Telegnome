//! All pinned messages as a small chat of their own. A click on one shows it in its chat.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{ComponentController, adw, gtk};
use tdlib_rs::types::Message;

use crate::components::message_bubble::id_and_day;
use crate::features::chat::history::HistoryMsg;
use crate::features::chat::preview::SmallChat;
use crate::modules::store::SharedStore;

/// As wide as the window that sends files.
const WIDTH: i32 = 660;
const HEIGHT_PER_MESSAGE: usize = 120;
const MIN_HEIGHT: usize = 320;
const MAX_HEIGHT: usize = 760;

pub struct PinnedWindow {
    dialog: adw::Dialog,
    chat: SmallChat,
    /// Unpins or hides all, as the user may.
    all: gtk::Button,
}

impl PinnedWindow {
    pub fn new(
        store: &SharedStore,
        on_pick: impl Fn(i64) + 'static,
        on_all: impl Fn() + 'static,
    ) -> Self {
        let chat = SmallChat::new(store);
        chat.ground.set_cursor_from_name(Some("pointer"));
        let all = gtk::Button::builder()
            .css_classes(["pill"])
            .halign(gtk::Align::Center)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        let view = adw::ToolbarView::builder()
            .css_classes(["pinned-window"])
            .build();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&chat.ground));
        view.add_bottom_bar(&all);
        let dialog = adw::Dialog::builder()
            .content_width(WIDTH)
            .child(&view)
            .build();
        chat.close_with(&dialog);

        let weak = dialog.downgrade();
        let close = Rc::new(move || {
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
        });
        let closes = close.clone();
        chat.ground.add_controller(picker(move |message_id| {
            closes();
            on_pick(message_id);
        }));
        all.connect_clicked(move |_| {
            close();
            on_all();
        });
        Self { dialog, chat, all }
    }

    pub fn is_open(&self) -> bool {
        self.dialog.is_mapped()
    }

    pub fn close(&self) {
        self.dialog.close();
    }

    /// `messages` come newest first.
    pub fn show(
        &mut self,
        store: &SharedStore,
        chat_id: i64,
        messages: &[Message],
        can_unpin: bool,
    ) {
        let shown = store.borrow();
        if let Some(chat) = shown.chats.get(&chat_id) {
            self.chat.show_look(&shown, chat);
        }
        drop(shown);

        let count = messages.len();
        let title = ngettext(
            "{count} Pinned Message",
            "{count} Pinned Messages",
            count as u32,
        );
        self.dialog
            .set_title(&title.replace("{count}", &count.to_string()));
        let height = (count * HEIGHT_PER_MESSAGE).clamp(MIN_HEIGHT, MAX_HEIGHT);
        self.dialog.set_content_height(height as i32);
        self.all.set_label(&if can_unpin {
            gettext("Unpin All Messages")
        } else {
            gettext("Hide Pinned Messages")
        });
        self.chat.history.emit(HistoryMsg::ShowOnly {
            chat_id,
            messages: messages.to_vec(),
        });
    }

    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        self.dialog.present(Some(parent));
    }
}

/// Takes the clicks before the messages do, except those that scroll.
fn picker(on_pick: impl Fn(i64) + 'static) -> gtk::GestureClick {
    let click = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    click.connect_pressed(|click, _, x, y| {
        let is_on_message = widgets_at(click, x, y).any(|widget| message_of(&widget).is_some());
        // Beside the messages are the scrollbar and the button to the end.
        click.set_state(if is_on_message {
            gtk::EventSequenceState::Claimed
        } else {
            gtk::EventSequenceState::Denied
        });
    });
    click.connect_released(move |click, _, x, y| {
        let message = widgets_at(click, x, y).find_map(|widget| message_of(&widget));
        if let Some(message_id) = message {
            on_pick(message_id);
        }
    });
    click
}

/// The widget there and all that it is in.
fn widgets_at(
    click: &gtk::GestureClick,
    x: f64,
    y: f64,
) -> impl Iterator<Item = gtk::Widget> + use<> {
    let picked = click
        .widget()
        .and_then(|ground| ground.pick(x, y, gtk::PickFlags::DEFAULT));
    std::iter::successors(picked, |widget| widget.parent())
}

/// A row of the list has the message inside, which is narrower.
fn message_of(widget: &gtk::Widget) -> Option<i64> {
    let row = id_and_day(widget).or_else(|| {
        let is_row = widget.css_name() == "row";
        id_and_day(&widget.first_child().filter(|_| is_row)?)
    });
    row.map(|(id, _)| id)
}
