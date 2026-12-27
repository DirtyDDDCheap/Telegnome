use gettextrs::gettext;
use std::fmt;

use tdlib_rs::enums::{MessageTopic, Messages};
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
