use gettextrs::gettext;
use std::fmt;

use tdlib_rs::enums::{MessageProperties, MessageTopic, Messages};
use tdlib_rs::functions;
use tdlib_rs::types::MessageSendOptions;

use super::Forward;
use crate::libs::tdlib;
use crate::libs::tdlib::{TdError, call};

pub enum ForwardError {
    /// TDLib answers with `null` for each message it can't forward; none forwarded is this error.
    Refused,
    Td(TdError),
}

impl fmt::Display for ForwardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForwardError::Refused => write!(f, "{}", gettext("This message can't be forwarded")),
            ForwardError::Td(error) => write!(f, "{error}"),
        }
    }
}

pub async fn forward_messages(
    forward: Forward,
    to_chat_id: i64,
    topic: Option<MessageTopic>,
    options: Option<MessageSendOptions>,
) -> Result<(), ForwardError> {
    let sent = call(functions::forward_messages(
        to_chat_id,
        topic,
        forward.from_chat_id,
        forward.message_ids,
        options,
        forward.hides_sender,
        forward.hides_caption,
        tdlib::client_id(),
    ))
    .await
    .map_err(ForwardError::Td)?;

    let Messages::Messages(sent) = sent;
    if sent.messages.iter().any(Option::is_some) {
        Ok(())
    } else {
        Err(ForwardError::Refused)
    }
}

/// Or the reason why the message can't be replied to in another chat.
pub async fn can_reply_elsewhere(chat_id: i64, message_id: i64) -> Result<(), String> {
    let id = tdlib::client_id();
    let MessageProperties::MessageProperties(properties) =
        functions::get_message_properties(chat_id, message_id, id)
            .await
            .map_err(|error| error.message)?;
    if properties.can_be_replied_in_another_chat {
        Ok(())
    } else {
        Err(gettext("This message can't be replied to in another chat"))
    }
}
