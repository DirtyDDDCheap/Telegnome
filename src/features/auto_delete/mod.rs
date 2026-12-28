//! When the messages of one chat delete themselves: a submenu of the chat's menu, and the times
//! that the timer in the message box offers.

use gettextrs::gettext;
use relm4::gtk;
use tdlib_rs::enums::{ChatMemberStatus, ChatType};
use tdlib_rs::functions;
use tdlib_rs::types::Chat;

use crate::components::submenu::{self, Level, Lines};
use crate::components::widgets::MenuParts;
use crate::libs::format::format_timer;
use crate::libs::tdlib::{self, call};
use crate::modules::store::Store;

/// The line in the chat's menu.
pub const ACTION: &str = "header.auto-delete";

const DAY: i32 = 24 * 60 * 60;
/// Telegram's month has 31 days here.
const TIMES: [i32; 4] = [0, DAY, 7 * DAY, 31 * DAY];
/// Telegram itself writes there.
const SERVICE_CHAT: i64 = 777_000;

pub fn can_change(store: &Store, chat: &Chat) -> bool {
    match &chat.r#type {
        ChatType::Private(_) => !store.is_saved_messages(chat) && chat.id != SERVICE_CHAT,
        // Secret chats have other times, and can't be opened here.
        ChatType::Secret(_) => false,
        ChatType::BasicGroup(_) | ChatType::Supergroup(_) => match store.member_status(chat) {
            Some(ChatMemberStatus::Creator(_)) => true,
            Some(ChatMemberStatus::Administrator(admin)) => admin.rights.can_change_info,
            _ => false,
        },
    }
}

/// Gives the line of an open menu its times.
pub fn attach_to(
    menu: &MenuParts,
    chat_id: i64,
    current: i32,
    on_error: impl Fn(String) + Clone + 'static,
) {
    if let Some(line) = submenu::plain_line_of(&menu.items, ACTION) {
        submenu::attach(&line, Level::First, move |lines| {
            fill(lines, chat_id, current, on_error);
        });
    }
}

pub fn popup(
    parent: &gtk::Widget,
    chat_id: i64,
    current: i32,
    on_error: impl Fn(String) + Clone + 'static,
) {
    submenu::popup(parent, |lines| fill(lines, chat_id, current, on_error));
}

fn fill(lines: &Lines, chat_id: i64, current: i32, on_error: impl Fn(String) + Clone + 'static) {
    for seconds in times(current) {
        let label = if seconds == 0 {
            gettext("Never")
        } else {
            format_timer(seconds)
        };
        let on_error = on_error.clone();
        lines.add_choice(&label, seconds == current, move || {
            if seconds != current {
                set(chat_id, seconds, on_error.clone());
            }
        });
    }
}

/// Another app may have set a time of its own.
fn times(current: i32) -> Vec<i32> {
    let mut times = TIMES.to_vec();
    let is_month = |time: i32| (28 * DAY..=31 * DAY).contains(&time);
    if is_month(current) {
        times.retain(|time| !is_month(*time));
    }
    if !times.contains(&current) {
        times.push(current);
        times.sort_unstable();
    }
    times
}

/// Telegram answers with an update of the chat and a message in it.
fn set(chat_id: i64, seconds: i32, on_error: impl Fn(String) + 'static) {
    let request =
        functions::set_chat_message_auto_delete_time(chat_id, seconds, tdlib::client_id());
    relm4::spawn_local(async move {
        if let Err(error) = call(request).await {
            on_error(error.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_another_app_is_offered_too() {
        assert_eq!(times(0), TIMES);
        assert_eq!(times(7 * DAY), TIMES);
        assert_eq!(times(3 * DAY), [0, DAY, 3 * DAY, 7 * DAY, 31 * DAY]);
    }

    #[test]
    fn there_is_one_month() {
        assert_eq!(times(30 * DAY), [0, DAY, 7 * DAY, 30 * DAY]);
    }
}
