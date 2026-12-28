//! What waits for the user in the open chat: messages that mention them and new reactions to
//! their own. Each counts as seen once its message is on the screen.

use std::collections::BTreeSet;

use tdlib_rs::enums::{FoundChatMessages, SearchMessagesFilter};

use super::jump::visible_rows;
use super::*;
use crate::components::widgets::{MenuEntry, PlainAction, add_context_menu, fill_menu};

/// Rows get their places in the frames after they were added.
pub(super) const LAYOUT_TIME: Duration = Duration::from_millis(300);
/// The most that Telegram answers with.
const LIMIT: i32 = 100;

pub(super) const ACTIONS: &[PlainAction<HistoryMsg>] = &[
    PlainAction {
        name: "read-mentions",
        msg: || HistoryMsg::ReadAll(Attention::Mention),
    },
    PlainAction {
        name: "read-reactions",
        msg: || HistoryMsg::ReadAll(Attention::Reaction),
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    Mention,
    Reaction,
}

/// Message ids.
#[derive(Default)]
pub struct Waiting {
    mentions: BTreeSet<i64>,
    reactions: BTreeSet<i64>,
}

impl Waiting {
    pub fn of(&self, kind: Attention) -> &BTreeSet<i64> {
        match kind {
            Attention::Mention => &self.mentions,
            Attention::Reaction => &self.reactions,
        }
    }

    fn of_mut(&mut self, kind: Attention) -> &mut BTreeSet<i64> {
        match kind {
            Attention::Mention => &mut self.mentions,
            Attention::Reaction => &mut self.reactions,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.mentions.is_empty() && self.reactions.is_empty()
    }

    /// Telegram forgets a mention or reaction with the message reported as viewed, on the
    /// screen or not.
    pub(super) fn without(&self, ids: impl Iterator<Item = i64>) -> Vec<i64> {
        ids.filter(|id| !self.mentions.contains(id) && !self.reactions.contains(id))
            .collect()
    }

    /// Takes out those that are among `seen`.
    fn take_seen(&mut self, seen: &[i64]) -> Vec<i64> {
        seen.iter()
            .copied()
            .filter(|id| self.mentions.remove(id) | self.reactions.remove(id))
            .collect()
    }
}

impl Attention {
    fn icon(self) -> gtk::Widget {
        match self {
            Attention::Mention => gtk::Label::new(Some("@")).upcast(),
            Attention::Reaction => gtk::Image::from_icon_name("emote-love-symbolic").upcast(),
        }
    }

    fn label(self) -> String {
        match self {
            Attention::Mention => gettext("Go to Mention"),
            Attention::Reaction => gettext("Go to Reaction"),
        }
    }

    fn filter(self) -> SearchMessagesFilter {
        match self {
            Attention::Mention => SearchMessagesFilter::UnreadMention,
            Attention::Reaction => SearchMessagesFilter::UnreadReaction,
        }
    }

    fn read_all_action(self) -> &'static str {
        match self {
            Attention::Mention => "attention.read-mentions",
            Attention::Reaction => "attention.read-reactions",
        }
    }
}

/// The round button above the one that scrolls down.
pub fn button(kind: Attention, sender: &ComponentSender<MessageHistory>) -> gtk::Overlay {
    let label = kind.label();
    let button = gtk::Button::builder()
        .child(&kind.icon())
        .tooltip_text(&label)
        .css_classes(["circular", "jump-button"])
        .margin_top(8)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    let input = sender.input_sender().clone();
    button.connect_clicked(move |_| input.emit(HistoryMsg::GoTo(kind)));

    let menu = gio::Menu::new();
    let read_all = MenuEntry {
        label: gettext("Read All"),
        action: kind.read_all_action(),
        target: None,
    };
    fill_menu(&menu, &[read_all]);
    add_context_menu(&button, &menu);

    gtk::Overlay::builder().child(&button).build()
}

impl MessageHistory {
    /// Asks for what waits in a chat that was just opened.
    pub(super) fn load_waiting(&mut self, sender: &ComponentSender<Self>) {
        self.waiting = Waiting::default();
        let Some(chat_id) = self.chat_id.filter(|_| !self.is_schedule && !self.is_fixed) else {
            return;
        };
        let topic = self.thread.as_ref().map(|thread| thread.topic());
        let counts = self.store.borrow().chats.get(&chat_id).map(|chat| {
            [
                (Attention::Mention, chat.unread_mention_count),
                (Attention::Reaction, chat.unread_reaction_count),
            ]
        });
        for (kind, _) in counts.into_iter().flatten().filter(|(_, count)| *count > 0) {
            let (topic, client_id) = (topic.clone(), tdlib::client_id());
            sender.oneshot_command(async move {
                let filter = Some(kind.filter());
                let found = functions::search_chat_messages(
                    chat_id,
                    topic,
                    String::new(),
                    None,
                    0,
                    0,
                    LIMIT,
                    filter,
                    client_id,
                );
                let message_ids = match found.await {
                    Ok(FoundChatMessages::FoundChatMessages(found)) => {
                        found.messages.iter().map(|message| message.id).collect()
                    }
                    Err(_) => Vec::new(),
                };
                HistoryCmd::Waiting {
                    chat_id,
                    kind,
                    message_ids,
                }
            });
        }
    }

    pub(super) fn note_waiting(&mut self, messages: &[Message]) {
        for message in messages {
            if message.contains_unread_mention {
                self.waiting.mentions.insert(message.id);
            }
            if !message.unread_reactions.is_empty() {
                self.waiting.reactions.insert(message.id);
            }
        }
    }

    pub(super) fn add_waiting(
        &mut self,
        kind: Attention,
        message_ids: Vec<i64>,
        sender: &ComponentSender<Self>,
    ) {
        self.waiting.of_mut(kind).extend(message_ids);
        self.look_soon(sender);
    }

    /// A message got new reactions, or all of them were seen, maybe on another device.
    pub(super) fn set_waiting(
        &mut self,
        kind: Attention,
        message_id: i64,
        is_waiting: bool,
        sender: &ComponentSender<Self>,
    ) {
        if !is_waiting {
            self.waiting.of_mut(kind).remove(&message_id);
        } else if self.find_row(message_id).is_some() {
            self.add_waiting(kind, vec![message_id], sender);
        } else if self.thread.is_some() {
            // It may be in another topic.
            self.load_waiting(sender);
        } else if !self.is_schedule && !self.is_fixed {
            self.waiting.of_mut(kind).insert(message_id);
        }
    }

    pub(super) fn look_soon(&mut self, sender: &ComponentSender<Self>) {
        let has_reason = self.has_unread
            || !self.waiting.is_empty()
            || !self.due_effects.is_empty()
            || self.awaits_translation();
        if self.looks_soon || !has_reason {
            return;
        }
        self.looks_soon = true;
        let sender = sender.clone();
        glib::timeout_add_local_once(LAYOUT_TIME, move || sender.input(HistoryMsg::Look));
    }

    /// Tells Telegram about what is on the screen.
    pub(super) fn see_waiting(&mut self) {
        // While the list jumps, its rows aren't where they are drawn.
        if self.waiting.is_empty()
            || self.awaits_target()
            || self.transition.is_held()
            || !self.is_watched()
        {
            return;
        }
        let seen: Vec<i64> = visible_rows(&self.messages.view)
            .into_iter()
            .flat_map(|(id, _)| self.album_ids(id))
            .collect();
        let read = self.waiting.take_seen(&seen);
        if !read.is_empty() {
            self.mark_read(read);
        }
    }

    /// To the oldest one.
    pub(super) fn go_to(&mut self, kind: Attention, sender: &ComponentSender<Self>) {
        let Some(message_id) = self.waiting.of_mut(kind).pop_first() else {
            return;
        };
        self.mark_read(vec![message_id]);
        self.show_message(message_id.into(), sender);
    }

    pub(super) fn read_all(&mut self, kind: Attention) {
        self.waiting.of_mut(kind).clear();
        let (Some(chat_id), client_id) = (self.chat_id, tdlib::client_id()) else {
            return;
        };
        let topic_id = self
            .thread
            .as_ref()
            .and_then(|thread| thread.forum_topic())
            .map(|topic| topic.forum_topic_id);
        relm4::spawn(async move {
            let _ = match (kind, topic_id) {
                (Attention::Mention, None) => {
                    functions::read_all_chat_mentions(chat_id, client_id).await
                }
                (Attention::Reaction, None) => {
                    functions::read_all_chat_reactions(chat_id, client_id).await
                }
                (Attention::Mention, Some(id)) => {
                    functions::read_all_forum_topic_mentions(chat_id, id, client_id).await
                }
                (Attention::Reaction, Some(id)) => {
                    functions::read_all_forum_topic_reactions(chat_id, id, client_id).await
                }
            };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_the_screen_stops_waiting() {
        let mut waiting = Waiting::default();
        waiting.of_mut(Attention::Mention).extend([1, 5]);
        waiting.of_mut(Attention::Reaction).extend([5, 9]);
        assert_eq!(waiting.take_seen(&[4, 5, 6]), [5]);
        assert_eq!(waiting.of(Attention::Mention).len(), 1);
        assert_eq!(waiting.of(Attention::Reaction).first(), Some(&9));
        assert!(waiting.take_seen(&[5]).is_empty());
        assert_eq!(waiting.without([1, 5, 9].into_iter()), [5]);
    }
}
