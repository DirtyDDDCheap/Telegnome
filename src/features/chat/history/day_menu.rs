//! A click on a date goes to where the day starts, and the next one on the same date tells what
//! was sent that day.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use tdlib_rs::enums::{FoundChatMessages, MessageTopic, SearchMessagesFilter};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::jump::visible_rows;
use super::*;
use crate::components::submenu::{self, Level};
use crate::components::widgets::{menu_item, popup_card};
use crate::features::chat::message_search::request::{first_message_of, last_message_by};
use crate::libs::day_range::DayRange;
use crate::modules::message_body::{self, MessageBody};

/// The most that Telegram answers at once; a day with more of a kind is rare.
const PAGE_SIZE: i32 = 100;
const TITLE_CHARS: i32 = 40;

/// The date of a message, and where in the history it was clicked.
pub type Press = (i64, f64, f64);

struct Kind {
    filter: SearchMessagesFilter,
    icon: &'static str,
    /// Opens as pictures; the others are listed.
    is_visual: bool,
    count: fn(u32) -> String,
}

const KINDS: [Kind; 6] = [
    Kind {
        filter: SearchMessagesFilter::PhotoAndVideo,
        icon: "ggram-picture-symbolic",
        is_visual: true,
        count: |count| ngettext("{count} photo or video", "{count} photos and videos", count),
    },
    Kind {
        filter: SearchMessagesFilter::Document,
        icon: "ggram-attach-symbolic",
        is_visual: false,
        count: |count| ngettext("{count} file", "{count} files", count),
    },
    Kind {
        filter: SearchMessagesFilter::Audio,
        icon: "ggram-playlist-symbolic",
        is_visual: false,
        count: |count| ngettext("{count} music file", "{count} music files", count),
    },
    Kind {
        filter: SearchMessagesFilter::VoiceAndVideoNote,
        icon: "ggram-mic-symbolic",
        is_visual: false,
        count: |count| ngettext("{count} voice message", "{count} voice messages", count),
    },
    Kind {
        filter: SearchMessagesFilter::Animation,
        icon: "ggram-video-symbolic",
        is_visual: true,
        count: |count| ngettext("{count} GIF", "{count} GIFs", count),
    },
    Kind {
        filter: SearchMessagesFilter::Url,
        icon: "ggram-link-symbolic",
        is_visual: false,
        count: |count| ngettext("{count} link", "{count} links", count),
    },
];

impl MessageHistory {
    /// The date that stays on top of the list.
    pub(super) fn press_sticky_day(
        &mut self,
        (x, y): (f64, f64),
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let top = visible_rows(&self.messages.view).into_iter().next();
        if let Some((_, row)) = top.and_then(|(id, _)| self.find_row(id)) {
            self.press_day((row.date_unix.into(), x, y), root, sender);
        }
    }

    pub(super) fn press_day(
        &mut self,
        (date, x, y): Press,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let date = glib::DateTime::from_unix_local(date).ok();
        let (Some(chat_id), Some(day)) = (
            self.chat_id,
            date.and_then(|date| DayRange::between(&date, &date)),
        ) else {
            return;
        };
        if self.is_schedule || self.selection.is_some() {
            return;
        }

        let topic = self.thread.as_ref().map(|thread| thread.topic());
        if self.pressed_day.as_ref() == Some(&day) {
            let sender = sender.clone();
            popup(root, (x, y), (chat_id, topic), day, move |message_id| {
                sender.input(HistoryMsg::JumpTo(message_id.into()));
            });
            return;
        }
        self.pressed_day = Some(day.clone());
        if self.thread.is_some() {
            // Telegram finds a day only in a whole chat.
            let first = (0..self.messages.len())
                .filter_map(|position| self.row_at(position))
                .find(|row| day.contains(row.date_unix));
            if let Some(row) = first {
                self.show_message(row.id.into(), sender);
            }
            return;
        }
        sender.oneshot_command(async move {
            match first_message_of(chat_id, &day).await {
                Ok(Some(message_id)) => HistoryCmd::OpenMessage {
                    chat_id,
                    target: message_id.into(),
                },
                Ok(None) => HistoryCmd::Done,
                Err(error) => HistoryCmd::Notice(error.to_string()),
            }
        });
    }
}

fn popup(
    root: &gtk::Overlay,
    place: (f64, f64),
    (chat_id, topic): (i64, Option<MessageTopic>),
    day: DayRange,
    on_pick: impl Fn(i64) + 'static,
) {
    let on_pick: Rc<dyn Fn(i64)> = Rc::new(on_pick);
    let root = root.clone();
    glib::spawn_future_local(async move {
        let found = messages_of(chat_id, topic, &day).await;
        if !root.is_mapped() {
            return;
        }
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["menu-lines"])
            .build();
        popup_card(root.upcast_ref(), place, &list, |menu| {
            for (kind, messages) in KINDS.iter().zip(found) {
                if !messages.is_empty() {
                    add_kind(&list, menu, &root, kind, messages, on_pick.clone());
                }
            }
            if list.first_child().is_none() {
                list.append(&submenu::notice(&gettext("No Results Found")));
            }
        });
    });
}

/// Of each kind, the newest first.
async fn messages_of(
    chat_id: i64,
    topic: Option<MessageTopic>,
    day: &DayRange,
) -> Vec<Vec<Message>> {
    let Ok(Some(last)) = last_message_by(chat_id, day.end()).await else {
        return Vec::new();
    };
    let asked: Vec<_> = KINDS
        .iter()
        .map(|kind| {
            let request = functions::search_chat_messages(
                chat_id,
                topic.clone(),
                String::new(),
                None,
                last.id,
                // The page would start after the last message otherwise.
                -1,
                PAGE_SIZE,
                Some(kind.filter.clone()),
                tdlib::client_id(),
            );
            let day = day.clone();
            glib::spawn_future_local(async move {
                let Ok(FoundChatMessages::FoundChatMessages(found)) = call(request).await else {
                    return Vec::new();
                };
                let mut messages = found.messages;
                messages.retain(|message| day.contains(message.date));
                messages
            })
        })
        .collect();
    let mut found = Vec::new();
    for messages in asked {
        found.push(messages.await.unwrap_or_default());
    }
    found
}

fn add_kind(
    list: &gtk::Box,
    menu: &gtk::Popover,
    root: &gtk::Overlay,
    kind: &Kind,
    messages: Vec<Message>,
    on_pick: Rc<dyn Fn(i64)>,
) {
    let count = messages.len() as u32;
    let label = (kind.count)(count).replace("{count}", &count.to_string());
    let (line, _) = menu_item(&label, Some(kind.icon));
    list.append(&line);
    if kind.is_visual {
        let (menu, root) = (menu.downgrade(), root.downgrade());
        // The day's first; the viewer goes on from there.
        let first = messages.into_iter().next_back();
        line.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            if let (Some(root), Some(message)) = (root.upgrade(), &first)
                && let Some(media) = media::media_of(&message.content)
            {
                let caption = message_body::text_of(message);
                viewer::present(&root, message.chat_id, message.id, &media, &caption);
            }
        });
        return;
    }

    let icon = kind.icon;
    submenu::attach(&line, Level::First, move |lines| {
        for message in &messages {
            let title = MessageBody::of(&message.content).summary();
            let title = message_body::snippet(&title);
            let label = format!("{} · {title}", format::format_time(message.date));
            let line = lines.add_plain(&label, icon);
            submenu::limit_width(&line, TITLE_CHARS);
            let (menu, on_pick, id) = (lines.menu.downgrade(), on_pick.clone(), message.id);
            line.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                on_pick(id);
            });
        }
    });
}
