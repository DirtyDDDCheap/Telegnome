use super::*;

use super::paging::PAGE_SIZE;

/// Where history pages come from: TDLib, or the bench's synthetic chats, which have no
/// local database phase.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HistorySource {
    Tdlib,
    Synthetic,
}

impl HistorySource {
    pub(super) fn current() -> Self {
        if bench::is_enabled() {
            HistorySource::Synthetic
        } else {
            HistorySource::Tdlib
        }
    }
}

/// The chat, or the thread in it, that the pages belong to.
#[derive(Clone, Copy)]
pub(super) struct Feed {
    pub(super) chat_id: i64,
    pub(super) part: Option<Part>,
    /// The messages that wait for their time, which come all at once.
    pub(super) is_schedule: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Part {
    Comments(i64),
    Topic(i32),
    Saved(i64),
}

/// Page from `from_message_id`; a negative `offset` reaches newer messages.
pub(super) fn request_history(
    sender: &ComponentSender<MessageHistory>,
    feed: Feed,
    from_message_id: i64,
    offset: i32,
    only_local: bool,
    into_cmd: impl FnOnce(i64, Vec<Message>) -> HistoryCmd + Send + 'static,
) {
    let Feed {
        chat_id,
        part,
        is_schedule,
    } = feed;
    if is_schedule && (from_message_id != 0 || bench::is_enabled()) {
        sender.spawn_oneshot_command(move || into_cmd(chat_id, Vec::new()));
        return;
    }
    #[cfg(feature = "bench")]
    if HistorySource::current() == HistorySource::Synthetic {
        let page = bench::history_page(chat_id, from_message_id, offset, PAGE_SIZE);
        sender.spawn_oneshot_command(move || {
            bench::simulate_history_latency();
            into_cmd(chat_id, page)
        });
        return;
    }

    sender.oneshot_command(async move {
        let (from, id) = (from_message_id, tdlib::client_id());
        let result = match part {
            Some(Part::Topic(topic_id)) => {
                functions::get_forum_topic_history(chat_id, topic_id, from, offset, PAGE_SIZE, id)
                    .await
            }
            Some(Part::Comments(thread_id)) => {
                functions::get_message_thread_history(
                    chat_id, thread_id, from, offset, PAGE_SIZE, id,
                )
                .await
            }
            Some(Part::Saved(id_of_saved)) => {
                functions::get_saved_messages_topic_history(
                    id_of_saved,
                    from,
                    offset,
                    PAGE_SIZE,
                    id,
                )
                .await
            }
            None if is_schedule => functions::get_chat_scheduled_messages(chat_id, id).await,
            None => {
                functions::get_chat_history(chat_id, from, offset, PAGE_SIZE, only_local, id).await
            }
        };
        match result {
            Ok(Messages::Messages(page)) => {
                into_cmd(chat_id, page.messages.into_iter().flatten().collect())
            }
            Err(error) => HistoryCmd::Failed(error.message),
        }
    });
}
