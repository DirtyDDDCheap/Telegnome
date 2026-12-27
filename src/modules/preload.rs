//! Fetches the newest messages of the first chats of the list, like Telegram for macOS: they
//! open with their messages then, and not with an empty page that waits for the network.

use std::time::Duration;

use relm4::gtk::glib;
use tdlib_rs::enums::Messages;
use tdlib_rs::functions;

use crate::libs::tdlib::{self, TdError, call};

pub const CHATS: usize = 30;
/// About a screen of messages.
const MESSAGES: i32 = 25;
/// The chat that opens at the start goes first.
const START_DELAY: Duration = Duration::from_secs(3);
/// Between two requests to Telegram's servers.
const PAUSE: Duration = Duration::from_millis(400);

/// One chat after the other. Those that have enough on this computer cost no request.
pub async fn fetch_newest(chat_ids: Vec<i64>) {
    let client = tdlib::client_id();
    glib::timeout_future(START_DELAY).await;
    for chat_id in chat_ids {
        if tdlib::client_id() != client {
            return;
        }
        if count_messages(chat_id, true, client).await == Ok(MESSAGES) {
            continue;
        }
        if let Err(TdError::RateLimited { .. }) = count_messages(chat_id, false, client).await {
            return;
        }
        glib::timeout_future(PAUSE).await;
    }
}

async fn count_messages(chat_id: i64, only_local: bool, client: i32) -> Result<i32, TdError> {
    let newest = functions::get_chat_history(chat_id, 0, 0, MESSAGES, only_local, client);
    let Messages::Messages(page) = call(newest).await?;
    Ok(i32::try_from(page.messages.len()).unwrap_or(MESSAGES))
}
