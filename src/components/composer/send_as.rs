//! Writing in a group as one of the user's channels, or as the group itself.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{ComponentSender, adw, gtk};
use tdlib_rs::enums::{ChatMessageSenders, ChatType, MessageSender};
use tdlib_rs::functions;
use tdlib_rs::types::ChatMessageSender;

use super::{Composer, ComposerCmd, ComposerMsg, ComposerOutput};
use crate::components::avatar;
use crate::components::faces::Face;
use crate::components::widgets::popup_card;
use crate::libs::format;
use crate::libs::tdlib::{self, call};
use crate::modules::message_body::sender_key;
use crate::modules::store::Store;

const BUTTON_SIDE: i32 = 40;
const PHOTO_SIDE: i32 = 32;
const MIN_WIDTH: i32 = 240;
const MAX_HEIGHT: i32 = 340;
const NAME_CHARS: i32 = 28;

/// The button left of the message box, with the photo of who writes.
pub struct SendAs {
    pub button: gtk::Button,
    photo: adw::Avatar,
    photo_file: Rc<Cell<i32>>,
    /// Whose senders were asked for.
    asked_id: Option<i64>,
    /// `None` until Telegram answers.
    senders: Option<Vec<ChatMessageSender>>,
}

impl SendAs {
    pub fn new(sender: &ComponentSender<Composer>) -> Self {
        let photo = adw::Avatar::new(BUTTON_SIDE, None, true);
        let button = gtk::Button::builder()
            .child(&photo)
            .valign(gtk::Align::End)
            .css_classes(["flat", "composer-button", "send-as"])
            .focus_on_click(false)
            .build();
        let input = sender.input_sender().clone();
        button.connect_clicked(move |_| input.emit(ComposerMsg::SendAsMenu));
        Self {
            button,
            photo,
            photo_file: Rc::default(),
            asked_id: None,
            senders: None,
        }
    }

    fn show(&self, face: &Face) {
        let label = format!("{}: {}", gettext("Send As"), face.name);
        self.photo.set_text(Some(&face.name));
        avatar::bind(&self.photo, &self.photo_file, face.photo.as_ref());
        self.button.set_tooltip_text(Some(&label));
        self.button
            .update_property(&[gtk::accessible::Property::Label(&label)]);
    }
}

impl Composer {
    /// Telegram names a sender only where there may be others.
    fn message_sender(&self) -> Option<MessageSender> {
        let store = self.store.borrow();
        store.chats.get(&self.chat_id?)?.message_sender_id.clone()
    }

    pub(super) fn has_sender_choice(&self) -> bool {
        let is_alone = (self.send_as.senders.as_ref()).is_some_and(|senders| senders.len() < 2);
        !is_alone
            && !self.has_recording()
            && !self.state.is_editing()
            && self.message_sender().is_some()
    }

    /// The group itself writes, which hides who of the admins it was.
    pub(super) fn is_anonymous(&self) -> bool {
        self.message_sender()
            .is_some_and(|sender| Some(sender_key(&sender)) == self.chat_id)
    }

    pub(super) fn refresh_sender(&mut self, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(current)) = (self.chat_id, self.message_sender()) else {
            return;
        };
        self.send_as.show(&Face::of(&self.store.borrow(), &current));
        if self.send_as.asked_id == Some(chat_id) {
            return;
        }
        self.send_as.asked_id = Some(chat_id);
        self.send_as.senders = None;
        sender.oneshot_command(async move {
            let request =
                functions::get_chat_available_message_senders(chat_id, tdlib::client_id());
            match call(request).await {
                Ok(ChatMessageSenders::ChatMessageSenders(found)) => ComposerCmd::Senders {
                    chat_id,
                    senders: found.senders,
                },
                Err(error) => ComposerCmd::Failed(error.to_string()),
            }
        });
    }

    /// They may be others the next time the chat opens.
    pub(super) fn forget_senders(&mut self) {
        self.send_as.asked_id = None;
        self.send_as.senders = None;
    }

    pub(super) fn senders_found(&mut self, chat_id: i64, senders: Vec<ChatMessageSender>) {
        if self.chat_id == Some(chat_id) {
            self.send_as.senders = Some(senders);
        }
    }

    pub(super) fn show_senders(&self, sender: &ComponentSender<Self>) {
        let (Some(senders), Some(current)) = (&self.send_as.senders, self.message_sender()) else {
            return;
        };
        let current = sender_key(&current);
        let store = self.store.borrow();
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        list.append(
            &gtk::Label::builder()
                .label(gettext("Send Message As"))
                .xalign(0.0)
                .css_classes(["caption-heading", "dim-label", "menu-title"])
                .build(),
        );
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(MAX_HEIGHT)
            .width_request(MIN_WIDTH)
            .child(&list)
            .build();
        // The one in use comes first.
        let (used, others): (Vec<_>, Vec<_>) = senders
            .iter()
            .partition(|it| sender_key(&it.sender) == current);
        popup_card(
            self.send_as.button.upcast_ref(),
            (0.0, 0.0),
            &scrolled,
            |menu| {
                for (it, is_used) in (used.into_iter().map(|it| (it, true)))
                    .chain(others.into_iter().map(|it| (it, false)))
                {
                    let is_locked = it.needs_premium && !store.is_premium();
                    let line = line(&store, &it.sender, is_used, is_locked);
                    let (input, menu) = (sender.input_sender().clone(), menu.downgrade());
                    let picked = it.sender.clone();
                    line.connect_clicked(move |_| {
                        if let Some(menu) = menu.upgrade() {
                            menu.popdown();
                        }
                        if !is_used {
                            input.emit(ComposerMsg::SendAs {
                                sender: picked.clone(),
                                is_locked,
                            });
                        }
                    });
                    list.append(&line);
                }
            },
        );
    }

    /// Telegram answers with an update of the chat.
    pub(super) fn choose_sender(
        &self,
        picked: MessageSender,
        is_locked: bool,
        sender: &ComponentSender<Self>,
    ) {
        if is_locked {
            let text = gettext("Only Telegram Premium subscribers can send as this one");
            let _ = sender.output(ComposerOutput::Toast(text));
            return;
        }
        let Some(chat_id) = self.chat_id else { return };
        sender.oneshot_command(async move {
            let request = functions::set_chat_message_sender(chat_id, picked, tdlib::client_id());
            match call(request).await {
                Ok(()) => ComposerCmd::Done,
                Err(error) => ComposerCmd::Failed(error.to_string()),
            }
        });
    }
}

fn line(store: &Store, sender: &MessageSender, is_used: bool, is_locked: bool) -> gtk::Button {
    let face = Face::of(store, sender);
    let photo = adw::Avatar::new(PHOTO_SIDE, Some(&face.name), true);
    avatar::bind(&photo, &Rc::default(), face.photo.as_ref());
    let label = |text: &str, classes: &[&str]| {
        gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(NAME_CHARS)
            .css_classes(classes.to_vec())
            .build()
    };
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    texts.append(&label(&face.name, &[]));
    texts.append(&label(&kind_of(store, sender), &["caption", "dim-label"]));
    let content = gtk::Box::builder().spacing(12).build();
    content.append(&photo);
    content.append(&texts);
    let mark = match (is_used, is_locked) {
        (true, _) => Some("ggram-check-symbolic"),
        (_, true) => Some("ggram-lock-symbolic"),
        _ => None,
    };
    if let Some(mark) = mark {
        content.append(&gtk::Image::from_icon_name(mark));
    }
    gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "menu-item", "menu-person"])
        .build()
}

fn kind_of(store: &Store, sender: &MessageSender) -> String {
    let MessageSender::Chat(sender) = sender else {
        return gettext("Personal account");
    };
    let is_channel = store.chats.get(&sender.chat_id).is_some_and(
        |chat| matches!(&chat.r#type, ChatType::Supergroup(group) if group.is_channel),
    );
    match (is_channel, store.member_count(sender.chat_id)) {
        (true, 0) => gettext("Channel"),
        (true, count) => format::subscribers(count),
        (false, 0) => gettext("Group"),
        (false, count) => format::members(count),
    }
}
