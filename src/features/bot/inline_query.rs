//! Bots that answer in the message box of any chat: "@gif cats".

use tdlib_rs::enums::{
    Chat, InlineQueryResult as Result_, InlineQueryResults, User as AnyUser, UserType, Users,
};
use tdlib_rs::functions;
use tdlib_rs::types::{File, InlineQueryResultsButton, Thumbnail};

use crate::features::media::{self, Media};
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};

const STICKER_SIDE: i32 = 88;

/// A message that is meant for a bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub username: String,
    pub query: String,
}

impl Asked {
    /// "@name" and a space begin the message; the rest is the question.
    pub fn of(text: &str) -> Option<Self> {
        let (username, query) = text.strip_prefix('@')?.split_once(' ')?;
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        (username.len() > 2 && username.chars().all(is_name)).then(|| Self {
            username: username.to_lowercase(),
            query: query.trim_start().to_owned(),
        })
    }
}

/// The user id of the bot. `None` for a person, or a bot that doesn't answer this way.
pub async fn find(username: String) -> Option<i64> {
    let Chat::Chat(chat) = call(functions::search_public_chat(username, client_id()))
        .await
        .ok()?;
    let AnyUser::User(user) = call(functions::get_user(chat.id, client_id())).await.ok()?;
    match user.r#type {
        UserType::Bot(bot) if bot.is_inline => Some(user.id),
        _ => None,
    }
}

/// The ids of the bots that the user has asked last.
pub async fn recent() -> Vec<i64> {
    match call(functions::get_recent_inline_bots(client_id())).await {
        Ok(Users::Users(users)) => users.user_ids,
        Err(_) => Vec::new(),
    }
}

#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub look: Look,
}

#[derive(Clone, Debug)]
pub enum Look {
    Picture(Box<Media>),
    Line {
        title: String,
        detail: String,
        image: Option<File>,
    },
}

#[derive(Clone, Debug)]
pub struct Page {
    pub query_id: i64,
    pub button: Option<InlineQueryResultsButton>,
    pub found: Vec<Found>,
    /// Empty after the last page.
    pub next: String,
}

pub async fn ask(bot: i64, chat_id: i64, query: String, offset: String) -> Result<Page, TdError> {
    let request =
        functions::get_inline_query_results(bot, chat_id, None, query, offset, client_id());
    let InlineQueryResults::InlineQueryResults(page) = call(request).await?;
    Ok(Page {
        query_id: page.inline_query_id,
        button: page.button,
        found: page.results.into_iter().map(found_of).collect(),
        next: page.next_offset,
    })
}

fn found_of(result: Result_) -> Found {
    let line = |title: String, detail: String, thumbnail: Option<Thumbnail>| Look::Line {
        title,
        detail,
        image: thumbnail.map(|thumbnail| thumbnail.file),
    };
    let file = |media: Media, title: String, detail: String| Look::Line {
        title: if title.is_empty() { media.title } else { title },
        detail: if detail.is_empty() {
            media.detail
        } else {
            detail
        },
        image: media.image,
    };
    let (id, look) = match result {
        Result_::Article(it) => {
            let detail = if it.description.is_empty() {
                it.url
            } else {
                it.description
            };
            (it.id, line(it.title, detail, it.thumbnail))
        }
        Result_::Contact(it) => {
            let name = format!("{} {}", it.contact.first_name, it.contact.last_name);
            let phone = it.contact.phone_number;
            (it.id, line(name.trim().to_owned(), phone, it.thumbnail))
        }
        Result_::Location(it) => {
            let place = format!("{:.5}, {:.5}", it.location.latitude, it.location.longitude);
            (it.id, line(it.title, place, it.thumbnail))
        }
        Result_::Venue(it) => (it.id, line(it.venue.title, it.venue.address, it.thumbnail)),
        Result_::Game(it) => {
            let image = media::photo_media(&it.game.photo).and_then(|media| media.image);
            let (title, detail) = (it.game.title, it.game.description);
            (
                it.id,
                Look::Line {
                    title,
                    detail,
                    image,
                },
            )
        }
        Result_::Animation(it) => (
            it.id,
            Look::Picture(Box::new(media::animation_media(&it.animation))),
        ),
        Result_::Sticker(it) => (
            it.id,
            Look::Picture(Box::new(media::sticker_media(&it.sticker, STICKER_SIDE))),
        ),
        Result_::Photo(it) => {
            let look = match media::photo_media(&it.photo) {
                Some(media) => Look::Picture(Box::new(media)),
                None => line(it.title, it.description, None),
            };
            (it.id, look)
        }
        Result_::Video(it) => {
            let detail = if it.description.is_empty() {
                format::format_duration(it.video.duration)
            } else {
                it.description
            };
            (it.id, file(media::video_media(&it.video), it.title, detail))
        }
        Result_::Audio(it) => (
            it.id,
            file(media::audio_media(&it.audio), String::new(), String::new()),
        ),
        Result_::Document(it) => (
            it.id,
            file(
                media::document_media(&it.document),
                it.title,
                it.description,
            ),
        ),
        Result_::VoiceNote(it) => {
            let detail = format::format_duration(it.voice_note.duration);
            (
                it.id,
                file(media::voice_media(&it.voice_note), it.title, detail),
            )
        }
    };
    Found { id, look }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(text: &str) -> Option<(String, String)> {
        Asked::of(text).map(|asked| (asked.username, asked.query))
    }

    #[test]
    fn a_name_and_a_space_ask_a_bot() {
        assert_eq!(asked("@gif "), Some(("gif".into(), String::new())));
        assert_eq!(
            asked("@Gif два коти"),
            Some(("gif".into(), "два коти".into()))
        );
        assert_eq!(asked("@gif"), None);
        assert_eq!(asked("see @gif cats"), None);
        assert_eq!(asked("@оля привіт"), None);
        assert_eq!(asked("@gif, cats"), None);
    }
}
