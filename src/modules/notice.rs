//! The sentence of a message that only tells what happened: who joined, what was renamed.

use gettextrs::{gettext, ngettext};
use tdlib_rs::enums::MessageSender;
use tdlib_rs::enums::{BotWriteAccessAllowReason, ChatTheme, MessageContent, TextEntityType};
use tdlib_rs::types::{
    Chat, FormattedText, Message, MessageChecklistTasksDone, TextEntity, TextEntityTypeMentionName,
    TextEntityTypeTextUrl,
};

use crate::components::links;
use crate::libs::format::{format_day, format_duration, format_time, format_timer};
use crate::modules::message_body::message_text;
use crate::modules::permissions::is_channel;
use crate::modules::rich_text::{self, plain, utf16_len};
use crate::modules::store::{Store, is_group};

/// How much of a pinned text is quoted.
const QUOTE_CHARS: usize = 40;

/// Whom a notice is about, and where.
#[derive(Clone, Copy)]
struct Scene<'a> {
    store: &'a Store,
    chat: Option<&'a Chat>,
    sender: &'a MessageSender,
    is_own: bool,
}

/// `None` for messages that somebody wrote.
pub fn of(store: &Store, message: &Message) -> Option<FormattedText> {
    let scene = Scene {
        store,
        chat: store.chats.get(&message.chat_id),
        sender: &message.sender_id,
        is_own: is_own(message.is_outgoing, &message.sender_id),
    };
    scene.sentence(&message.content)
}

/// The notice of a pinned message once its text is known.
pub fn of_pinned(
    store: &Store,
    (sender, is_outgoing): (&MessageSender, bool),
    (message_id, text): (i64, &str),
) -> FormattedText {
    let scene = Scene {
        store,
        chat: None,
        sender,
        is_own: is_own(is_outgoing, sender),
    };
    let quote = rich_text::one_line(&plain(text), QUOTE_CHARS)
        .text
        .replace(" …", "…");
    let link = TextEntityType::TextUrl(TextEntityTypeTextUrl {
        url: links::message_link(message_id),
    });
    scene.by_sender(
        gettext("{name} pinned “{text}”"),
        gettext("You pinned “{text}”"),
        &[("text", marked(quote, [link]))],
    )
}

/// The user may write as a channel, which then has the name in the notice.
fn is_own(is_outgoing: bool, sender: &MessageSender) -> bool {
    is_outgoing && matches!(sender, MessageSender::User(_))
}

type Values<'a> = &'a [(&'a str, FormattedText)];

impl Scene<'_> {
    fn sentence(&self, content: &MessageContent) -> Option<FormattedText> {
        let is_channel = self.chat.is_some_and(is_channel);
        let text = match content {
            MessageContent::MessageChatAddMembers(m) => self.added(&m.member_user_ids),
            MessageContent::MessageChatJoinByLink if is_channel => self.by_sender(
                gettext("{name} joined the channel"),
                gettext("You joined the channel"),
                &[],
            ),
            MessageContent::MessageChatJoinByLink => self.by_sender(
                gettext("{name} joined the group via invite link"),
                gettext("You joined the group via invite link"),
                &[],
            ),
            MessageContent::MessageChatJoinByRequest if is_channel => self.by_sender(
                gettext("{name} joined the channel by request"),
                gettext("Your request to join the channel was approved"),
                &[],
            ),
            MessageContent::MessageChatJoinByRequest => self.by_sender(
                gettext("{name} was accepted to the group"),
                gettext("Your request to join the group was approved"),
                &[],
            ),
            MessageContent::MessageChatJoinFromCommunity(_) => self.by_sender(
                gettext("{name} joined the group via community"),
                gettext("You joined the group via community"),
                &[],
            ),
            MessageContent::MessageChatDeleteMember(m) => self.removed(m.user_id),
            MessageContent::MessageSupergroupChatCreate(_) if is_channel => {
                plain(&gettext("Channel created"))
            }
            MessageContent::MessageSupergroupChatCreate(m) => self.created(&m.title),
            MessageContent::MessageBasicGroupChatCreate(m) => self.created(&m.title),
            MessageContent::MessageChatUpgradeTo(_) | MessageContent::MessageChatUpgradeFrom(_) => {
                plain(&gettext("This group was upgraded to a supergroup"))
            }
            MessageContent::MessageChatChangeTitle(m) if is_channel => filled(
                &gettext("Channel renamed to “{title}”"),
                &[("title", plain(&m.title))],
            ),
            MessageContent::MessageChatChangeTitle(m) => self.by_sender(
                gettext("{name} changed the group name to “{title}”"),
                gettext("You changed the group name to “{title}”"),
                &[("title", plain(&m.title))],
            ),
            MessageContent::MessageChatChangePhoto(_) if is_channel => {
                plain(&gettext("Channel photo updated"))
            }
            MessageContent::MessageChatChangePhoto(_) => self.by_sender(
                gettext("{name} updated group photo"),
                gettext("You updated group photo"),
                &[],
            ),
            MessageContent::MessageChatDeletePhoto if is_channel => {
                plain(&gettext("Channel photo removed"))
            }
            MessageContent::MessageChatDeletePhoto => self.by_sender(
                gettext("{name} removed group photo"),
                gettext("You removed group photo"),
                &[],
            ),
            MessageContent::MessagePinMessage(_) => self.by_sender(
                gettext("{name} pinned a message"),
                gettext("You pinned a message"),
                &[],
            ),
            MessageContent::MessageScreenshotTaken => self.by_sender(
                gettext("{name} took a screenshot!"),
                gettext("You took a screenshot!"),
                &[],
            ),
            MessageContent::MessageContactRegistered => self.by_sender(
                gettext("{name} joined Telegram"),
                gettext("You joined Telegram"),
                &[],
            ),
            MessageContent::MessageChatSetMessageAutoDeleteTime(m) => {
                self.timer(m.message_auto_delete_time)
            }
            MessageContent::MessageChatSetBackground(_) => self.by_sender(
                gettext("{name} set a new wallpaper for this chat"),
                gettext("You set a new wallpaper for this chat"),
                &[],
            ),
            MessageContent::MessageChatSetTheme(m) => self.theme(m.theme.as_ref()),
            MessageContent::MessageBotWriteAccessAllowed(m) => access(&m.reason),
            MessageContent::MessageCustomServiceAction(m) => plain(&m.text),
            MessageContent::MessageGameScore(m) => self.by_sender(
                gettext("{name} scored {score} in the game"),
                gettext("You scored {score} in the game"),
                &[("score", plain(&m.score.to_string()))],
            ),
            MessageContent::MessageChecklistTasksDone(m) => self.tasks_done(m),
            MessageContent::MessageChecklistTasksAdded(m) => {
                let tasks = m.tasks.iter().map(|task| format!("“{}”", task.text.text));
                self.tasks_added(&tasks.collect::<Vec<_>>())
            }
            MessageContent::MessageChatAddedToCommunity(_)
            | MessageContent::MessageChatRemovedFromCommunity
            | MessageContent::MessagePaymentSuccessful(_)
            | MessageContent::MessagePaymentRefunded(_) => plain(&message_text(content)),
            _ => {
                return self
                    .of_topic(content)
                    .or_else(|| self.of_video_chat(content));
            }
        };
        Some(text)
    }

    fn of_topic(&self, content: &MessageContent) -> Option<FormattedText> {
        let text = match content {
            MessageContent::MessageForumTopicCreated(m) => filled(
                &gettext("The topic “{name}” was created"),
                &[("name", plain(&m.name))],
            ),
            MessageContent::MessageForumTopicEdited(m) if m.name.is_empty() => self.by_sender(
                gettext("{name} changed the topic icon"),
                gettext("You changed the topic icon"),
                &[],
            ),
            MessageContent::MessageForumTopicEdited(m) => self.by_sender(
                gettext("{name} changed the topic name to “{title}”"),
                gettext("You changed the topic name to “{title}”"),
                &[("title", plain(&m.name))],
            ),
            MessageContent::MessageForumTopicIsClosedToggled(m) if m.is_closed => self.by_sender(
                gettext("{name} closed the topic"),
                gettext("You closed the topic"),
                &[],
            ),
            MessageContent::MessageForumTopicIsClosedToggled(_) => self.by_sender(
                gettext("{name} reopened the topic"),
                gettext("You reopened the topic"),
                &[],
            ),
            MessageContent::MessageForumTopicIsHiddenToggled(m) if m.is_hidden => self.by_sender(
                gettext("{name} hid the General topic"),
                gettext("You hid the General topic"),
                &[],
            ),
            MessageContent::MessageForumTopicIsHiddenToggled(_) => self.by_sender(
                gettext("{name} showed the General topic"),
                gettext("You showed the General topic"),
                &[],
            ),
            _ => return None,
        };
        Some(text)
    }

    fn of_video_chat(&self, content: &MessageContent) -> Option<FormattedText> {
        let is_channel = self.chat.is_some_and(is_channel);
        let text = match content {
            MessageContent::MessageVideoChatStarted(_) if is_channel => {
                plain(&gettext("Live stream started"))
            }
            MessageContent::MessageVideoChatStarted(_) => self.by_sender(
                gettext("{name} started a video chat"),
                gettext("You started a video chat"),
                &[],
            ),
            MessageContent::MessageVideoChatEnded(m) => {
                let values = [("time", plain(&format_duration(m.duration)))];
                if is_channel {
                    filled(&gettext("Live stream ended ({time})"), &values)
                } else {
                    self.by_sender(
                        gettext("{name} ended the video chat ({time})"),
                        gettext("You ended the video chat ({time})"),
                        &values,
                    )
                }
            }
            MessageContent::MessageVideoChatScheduled(m) => {
                let time = gettext("{day} at {time}")
                    .replace("{day}", &format_day(m.start_date))
                    .replace("{time}", &format_time(m.start_date));
                let values = [("time", plain(&time))];
                if is_channel {
                    filled(&gettext("Live stream scheduled for {time}"), &values)
                } else {
                    self.by_sender(
                        gettext("{name} scheduled a video chat for {time}"),
                        gettext("You scheduled a video chat for {time}"),
                        &values,
                    )
                }
            }
            MessageContent::MessageInviteVideoChatParticipants(m)
                if m.user_ids == [self.store.my_id()] =>
            {
                let template = gettext("{name} invited you to the video chat");
                filled(&template, &[("name", self.sender())])
            }
            MessageContent::MessageInviteVideoChatParticipants(m) => self.by_sender(
                gettext("{name} invited {people} to the video chat"),
                gettext("You invited {people} to the video chat"),
                &[("people", self.people(&m.user_ids))],
            ),
            _ => return None,
        };
        Some(text)
    }

    /// Who comes by themselves is told as the one who added them.
    fn added(&self, user_ids: &[i64]) -> FormattedText {
        let is_by_themselves =
            matches!(self.sender, MessageSender::User(s) if [s.user_id] == user_ids);
        if is_by_themselves && self.chat.is_some_and(is_channel) {
            return self.by_sender(
                gettext("{name} joined the channel"),
                gettext("You joined the channel"),
                &[],
            );
        }
        if is_by_themselves {
            return self.by_sender(
                gettext("{name} joined the group"),
                gettext("You joined the group"),
                &[],
            );
        }
        if user_ids == [self.store.my_id()] {
            return filled(&gettext("{name} invited you"), &[("name", self.sender())]);
        }
        self.by_sender(
            gettext("{name} invited {people}"),
            gettext("You invited {people}"),
            &[("people", self.people(user_ids))],
        )
    }

    fn removed(&self, user_id: i64) -> FormattedText {
        if matches!(self.sender, MessageSender::User(s) if s.user_id == user_id) {
            return self.by_sender(
                gettext("{name} left the group"),
                gettext("You left the group"),
                &[],
            );
        }
        if user_id == self.store.my_id() {
            return filled(&gettext("{name} removed you"), &[("name", self.sender())]);
        }
        self.by_sender(
            gettext("{name} removed {people}"),
            gettext("You removed {people}"),
            &[("people", self.people(&[user_id]))],
        )
    }

    fn created(&self, title: &str) -> FormattedText {
        self.by_sender(
            gettext("{name} created the group “{title}”"),
            gettext("You created the group “{title}”"),
            &[("title", plain(title))],
        )
    }

    fn timer(&self, seconds: i32) -> FormattedText {
        let is_channel = self.chat.is_some_and(is_channel);
        // Telegram doesn't tell a group which admin it was.
        let is_by_admin = self.chat.is_some_and(is_group) && !self.is_own;
        let values = [("time", plain(&format_timer(seconds)))];
        match (seconds, is_channel, is_by_admin) {
            (0, true, _) => plain(&gettext(
                "Messages in this channel will no longer be automatically deleted",
            )),
            (0, _, true) => plain(&gettext("A group admin disabled the auto-delete timer")),
            (0, ..) => self.by_sender(
                gettext("{name} disabled the auto-delete timer"),
                gettext("You disabled the auto-delete timer"),
                &[],
            ),
            (_, true, _) => filled(
                &gettext("Messages in this channel will be automatically deleted after {time}"),
                &values,
            ),
            (_, _, true) => filled(
                &gettext("A group admin set messages to auto-delete after {time}"),
                &values,
            ),
            _ => self.by_sender(
                gettext("{name} set messages to auto-delete after {time}"),
                gettext("You set messages to auto-delete after {time}"),
                &values,
            ),
        }
    }

    fn theme(&self, theme: Option<&ChatTheme>) -> FormattedText {
        match theme {
            Some(ChatTheme::Emoji(theme)) => self.by_sender(
                gettext("{name} changed the chat theme to {theme}"),
                gettext("You changed the chat theme to {theme}"),
                &[("theme", plain(&theme.name))],
            ),
            Some(ChatTheme::Gift(_)) => self.by_sender(
                gettext("{name} changed the chat theme"),
                gettext("You changed the chat theme"),
                &[],
            ),
            None => self.by_sender(
                gettext("{name} disabled the chat theme"),
                gettext("You disabled the chat theme"),
                &[],
            ),
        }
    }

    fn tasks_done(&self, tasks: &MessageChecklistTasksDone) -> FormattedText {
        let done = tasks.marked_as_done_task_ids.len() as u32;
        let undone = tasks.marked_as_not_done_task_ids.len() as u32;
        let (count, other, own) = if done == 0 {
            (
                undone,
                ngettext(
                    "{name} marked {count} task as not done",
                    "{name} marked {count} tasks as not done",
                    undone,
                ),
                ngettext(
                    "You marked {count} task as not done",
                    "You marked {count} tasks as not done",
                    undone,
                ),
            )
        } else {
            (
                done,
                ngettext(
                    "{name} marked {count} task as done",
                    "{name} marked {count} tasks as done",
                    done,
                ),
                ngettext(
                    "You marked {count} task as done",
                    "You marked {count} tasks as done",
                    done,
                ),
            )
        };
        self.by_sender(other, own, &[("count", plain(&count.to_string()))])
    }

    fn tasks_added(&self, tasks: &[String]) -> FormattedText {
        let count = tasks.len() as u32;
        self.by_sender(
            ngettext(
                "{name} added a new task {tasks}",
                "{name} added new tasks {tasks}",
                count,
            ),
            ngettext(
                "You added a new task {tasks}",
                "You added new tasks {tasks}",
                count,
            ),
            &[("tasks", plain(&tasks.join(", ")))],
        )
    }

    /// `own` is the sentence about the user, which in many languages has other verbs.
    fn by_sender(&self, other: String, own: String, values: Values) -> FormattedText {
        if self.is_own {
            return filled(&own, values);
        }
        let mut values = values.to_vec();
        values.push(("name", self.sender()));
        filled(&other, &values)
    }

    fn sender(&self) -> FormattedText {
        match self.sender {
            MessageSender::User(sender) => self.person(sender.user_id),
            MessageSender::Chat(_) => {
                marked(self.store.sender_name(self.sender), [TextEntityType::Bold])
            }
        }
    }

    fn people(&self, user_ids: &[i64]) -> FormattedText {
        rich_text::join(user_ids.iter().map(|id| self.person(*id)), ", ")
    }

    fn person(&self, user_id: i64) -> FormattedText {
        let user = self.store.users.get(&user_id);
        let name = user.map(crate::modules::store::user_name);
        let link = TextEntityType::MentionName(TextEntityTypeMentionName { user_id });
        marked(name.unwrap_or_default(), [TextEntityType::Bold, link])
    }
}

fn access(reason: &BotWriteAccessAllowReason) -> FormattedText {
    match reason {
        BotWriteAccessAllowReason::ConnectedWebsite(site) => filled(
            &gettext("You allowed this bot to message you when you logged in on {site}"),
            &[("site", plain(&site.domain_name))],
        ),
        BotWriteAccessAllowReason::AddedToAttachmentMenu => plain(&gettext(
            "You allowed this bot to message you when you added it to your attachment menu",
        )),
        _ => plain(&gettext("You allowed this bot to message you")),
    }
}

fn marked(text: String, kinds: impl IntoIterator<Item = TextEntityType>) -> FormattedText {
    let length = utf16_len(&text);
    let entity = |r#type| TextEntity {
        offset: 0,
        length,
        r#type,
    };
    FormattedText {
        entities: kinds.into_iter().map(entity).collect(),
        text,
    }
}

/// Puts the values in place of their `{key}` and keeps their formatting.
fn filled(template: &str, values: Values) -> FormattedText {
    let mut parts = Vec::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        parts.push(plain(before));
        let Some((key, after)) = after.split_once('}') else {
            break;
        };
        let value = values.iter().find(|(name, _)| *name == key);
        parts.extend(value.map(|(_, value)| value.clone()));
        rest = after;
    }
    parts.push(plain(rest));
    rich_text::join(parts, "")
}

#[cfg(all(test, feature = "bench"))]
mod tests {
    use tdlib_rs::enums::Update;
    use tdlib_rs::types::{
        MessageChatAddMembers, MessageChatDeleteMember, MessageText, UpdateUser,
    };

    use super::*;
    use crate::bench::fixtures;

    fn store_with(names: &[(i64, &str)]) -> Store {
        let mut store = Store::default();
        for (id, name) in names {
            let mut user = fixtures::user(*id);
            (user.first_name, user.last_name) = (name.to_string(), String::new());
            store.apply(Update::User(UpdateUser { user }));
        }
        store
    }

    fn notice(store: &Store, sender: i64, content: MessageContent) -> Option<FormattedText> {
        let mut message = fixtures::message(sender, 1, "");
        message.content = content;
        of(store, &message)
    }

    #[test]
    fn a_notice_names_the_people_and_links_them() {
        let store = store_with(&[(1, "Анна"), (2, "😀 Bo")]);
        let add = MessageContent::MessageChatAddMembers(MessageChatAddMembers {
            member_user_ids: vec![2],
        });
        let text = notice(&store, 1, add).unwrap();
        assert_eq!(text.text, "Анна invited 😀 Bo");
        let links: Vec<_> = (text.entities.iter())
            .filter(|entity| matches!(entity.r#type, TextEntityType::MentionName(_)))
            .map(|entity| (entity.offset, entity.length))
            .collect();
        assert_eq!(links, [(0, 4), (13, 5)]);
    }

    #[test]
    fn coming_and_going_by_oneself_has_words_of_its_own() {
        let store = store_with(&[(1, "Anna")]);
        let join = MessageContent::MessageChatAddMembers(MessageChatAddMembers {
            member_user_ids: vec![1],
        });
        let leave = MessageContent::MessageChatDeleteMember(MessageChatDeleteMember { user_id: 1 });
        let text = |content| notice(&store, 1, content).unwrap().text;
        assert_eq!(text(join), "Anna joined the group");
        assert_eq!(text(leave), "Anna left the group");
    }

    #[test]
    fn a_written_message_is_no_notice() {
        let store = store_with(&[(1, "Anna")]);
        let content = MessageContent::MessageText(MessageText {
            text: plain("Hi"),
            link_preview: None,
            link_preview_options: None,
        });
        assert_eq!(notice(&store, 1, content), None);
    }
}
