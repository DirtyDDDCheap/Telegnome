//! Where the messages below a search come from.

use tdlib_rs::enums::{
    Chat, FoundChatMessages, FoundMessages, SearchMessagesChatTypeFilter, SearchMessagesFilter,
};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::SearchTab;
use crate::libs::day_range::DayRange;
use crate::libs::tdlib::{self, TdError, call};

const PAGE: i32 = 50;

pub struct Request {
    pub tab: SearchTab,
    pub query: String,
    /// The end of the previous page, empty for the first one.
    pub offset: String,
    /// The chat of [`SearchTab::ThisChat`].
    pub chat_id: Option<i64>,
    pub chat_type: Option<SearchMessagesChatTypeFilter>,
    pub days: Option<DayRange>,
}

pub struct Page {
    pub messages: Vec<Message>,
    /// Empty after the last page.
    pub next_offset: String,
}

impl From<FoundMessages> for Page {
    fn from(FoundMessages::FoundMessages(found): FoundMessages) -> Self {
        Self {
            messages: found.messages,
            next_offset: found.next_offset,
        }
    }
}

impl Request {
    pub async fn send(self) -> Result<Page, TdError> {
        let client_id = tdlib::client_id();
        match (self.tab, self.chat_id) {
            (SearchTab::ThisChat, Some(chat_id)) => {
                let from = self.offset.parse().unwrap_or_default();
                let request = functions::search_chat_messages(
                    chat_id,
                    None,
                    self.query,
                    None,
                    from,
                    0,
                    PAGE,
                    Some(SearchMessagesFilter::Empty),
                    client_id,
                );
                let FoundChatMessages::FoundChatMessages(found) = call(request).await?;
                let next = Some(found.next_from_message_id).filter(|&id| id != 0);
                Ok(Page {
                    messages: found.messages,
                    next_offset: next.map(|id| id.to_string()).unwrap_or_default(),
                })
            }
            (SearchTab::PublicPosts, _) => {
                let request = functions::search_public_messages_by_tag(
                    self.query,
                    self.offset,
                    PAGE,
                    client_id,
                );
                Ok(call(request).await?.into())
            }
            (tab, _) => {
                let days = self.days.as_ref();
                let (min_date, max_date) = days.map_or((0, 0), |days| (days.start(), days.end()));
                let request = functions::search_messages(
                    None,
                    self.query,
                    self.offset,
                    PAGE,
                    Some(tab.filter()),
                    self.chat_type,
                    min_date,
                    max_date,
                    client_id,
                );
                Ok(call(request).await?.into())
            }
        }
    }
}

/// Whether the whole search is one #hashtag or $CASHTAG.
pub fn is_tag(query: &str) -> bool {
    let name = query.strip_prefix(['#', '$']).unwrap_or_default();
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_@".contains(c))
}

/// Where to search a clicked tag: "#tag@name" names another chat than the one it is in.
pub async fn place_of(tag: &str, chat_id: Option<i64>) -> (String, Option<i64>) {
    let (tag, username) = split_tag(tag);
    let Some(username) = username else {
        return (tag.to_owned(), chat_id);
    };
    let chat = functions::search_public_chat(username.to_owned(), tdlib::client_id());
    let named = call(chat).await.map(|Chat::Chat(chat)| chat.id);
    (tag.to_owned(), named.ok().or(chat_id))
}

/// "#tag@name" means the tag in the chat with that username.
fn split_tag(tag: &str) -> (&str, Option<&str>) {
    match tag.split_once('@') {
        Some((tag, name)) if !name.is_empty() => (tag, Some(name)),
        _ => (tag, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_one_word() {
        assert!(is_tag("#gnome"));
        assert!(is_tag("#київ_2026"));
        assert!(is_tag("$TON"));
        assert!(!is_tag("#"));
        assert!(!is_tag("gnome"));
        assert!(!is_tag("#gnome shell"));
    }

    #[test]
    fn a_tag_may_name_its_chat() {
        assert_eq!(split_tag("#news@durov"), ("#news", Some("durov")));
        assert_eq!(split_tag("#news"), ("#news", None));
    }
}
