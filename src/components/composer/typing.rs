use std::time::{Duration, Instant};

use tdlib_rs::enums::{ChatAction, MessageTopic};
use tdlib_rs::functions;

use crate::libs::tdlib;

/// TDLib expects a repeated "typing" action while the user keeps typing.
const TYPING_REPEAT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
enum TypingAction {
    Send,
    Cancel,
    Skip,
}

#[derive(Default)]
pub struct Typing {
    last_sent: Option<Instant>,
    /// Where the last action went, to cancel it there.
    topic: Option<MessageTopic>,
}

impl Typing {
    pub fn on_text_changed(
        &mut self,
        chat_id: i64,
        topic: Option<MessageTopic>,
        is_empty: bool,
        is_editing: bool,
    ) {
        let now = Instant::now();

        match typing_action(self.last_sent, now, is_empty, is_editing) {
            TypingAction::Send => {
                self.last_sent = Some(now);
                self.topic = topic.clone();
                send(chat_id, topic, Some(ChatAction::Typing));
            }
            TypingAction::Cancel => self.cancel(chat_id),
            TypingAction::Skip => {}
        }
    }

    /// "Recording a voice message", as long as it is called.
    pub fn on_recording(&mut self, chat_id: i64, topic: Option<MessageTopic>, is_video: bool) {
        let now = Instant::now();
        let is_told = |last: Instant| now.duration_since(last) < TYPING_REPEAT;
        if self.last_sent.is_some_and(is_told) {
            return;
        }
        self.last_sent = Some(now);
        self.topic = topic.clone();
        let action = if is_video {
            ChatAction::RecordingVideoNote
        } else {
            ChatAction::RecordingVoiceNote
        };
        send(chat_id, topic, Some(action));
    }

    pub fn cancel(&mut self, chat_id: i64) {
        if self.last_sent.take().is_some() {
            send(chat_id, self.topic.take(), None);
        }
    }
}

fn typing_action(
    last: Option<Instant>,
    now: Instant,
    is_empty: bool,
    is_editing: bool,
) -> TypingAction {
    if is_editing {
        return TypingAction::Skip;
    }

    match (is_empty, last) {
        (true, Some(_)) => TypingAction::Cancel,
        (true, None) => TypingAction::Skip,
        (false, Some(last)) if now.duration_since(last) < TYPING_REPEAT => TypingAction::Skip,
        (false, _) => TypingAction::Send,
    }
}

fn send(chat_id: i64, topic: Option<MessageTopic>, action: Option<ChatAction>) {
    let id = tdlib::client_id();
    relm4::spawn(async move {
        let _ = functions::send_chat_action(chat_id, topic, action, id).await;
    });
}
