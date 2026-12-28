//! What a user does in the demo: sending, forwarding, voting, editing, pinning and reading.

use crate::lively::{chat_history, count_votes, is_lively, somebody_answers};
use crate::made_up;
use crate::markup::mark;
use crate::*;

const STEP: i64 = 1 << 20;

fn number(value: &Value, key: &str) -> i64 {
    let value = &value[key];
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or_default()
}

fn numbers(value: &Value) -> Vec<i64> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(Value::as_i64).collect()
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

pub(crate) fn next_id(account: &Client, chat: i64) -> i64 {
    let last = account.messages.get(&chat).and_then(|it| it.last());
    last.map_or(STEP, |message| (message.id / STEP + 1) * STEP)
}

fn find<'a>(account: &'a mut Client, request: &Value) -> Option<&'a mut t::Message> {
    let id = number(request, "message_id");
    let messages = account.messages.get_mut(&number(request, "chat_id"))?;
    messages.iter_mut().find(|message| message.id == id)
}

/// The last message, the place in the list and the unread count of a chat.
fn chat_news(account: &mut Client, chat: i64) -> Vec<Value> {
    let last = account
        .messages
        .get(&chat)
        .and_then(|it| it.last())
        .cloned();
    let Some(it) = account.chats.iter_mut().find(|it| it.id == chat) else {
        return vec![];
    };
    if let Some(position) = it.positions.first_mut()
        && !position.is_pinned
        && last.as_ref().map(|it| it.id) > it.last_message.as_ref().map(|it| it.id)
    {
        position.order = place(last.as_ref(), false);
    }
    it.last_message = last;
    vec![
        json!({
            "@type":"updateChatLastMessage","chat_id":chat,
            "last_message":it.last_message.clone().map(|it| v(Message::Message(it))),
            "positions":it.positions
        }),
        json!({
            "@type":"updateChatReadInbox","chat_id":chat,
            "last_read_inbox_message_id":it.last_read_inbox_message_id,
            "unread_count":it.unread_count
        }),
    ]
}

/// A message from somebody else.
pub(crate) fn arrive(account: &mut Client, message: t::Message) -> Vec<Value> {
    let chat = message.chat_id;
    let messages = account.messages.entry(chat).or_default();
    messages.push(message.clone());
    if let Some(it) = account.chats.iter_mut().find(|it| it.id == chat) {
        it.unread_count += 1;
    }
    let mut news = vec![v(Update::NewMessage(t::UpdateNewMessage { message }))];
    news.extend(chat_news(account, chat));
    news
}

fn file_of(input: &Value) -> t::File {
    match input["path"].as_str() {
        Some(path) => local(path.to_owned()),
        None => network::known(number(input, "id") as i32),
    }
}

fn file_name(input: &Value) -> String {
    let path = input["path"].as_str().unwrap_or("file");
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn thumbnail_of(input: &Value) -> Option<t::Thumbnail> {
    let thumbnail = &input["thumbnail"];
    let path = thumbnail["thumbnail"]["path"].as_str()?;
    Some(t::Thumbnail {
        format: ThumbnailFormat::Jpeg,
        width: number(thumbnail, "width") as i32,
        height: number(thumbnail, "height") as i32,
        file: local(path.to_owned()),
    })
}

/// Everybody has one reaction to a message; a new one takes the place of the old one.
fn react(message: &mut t::Message, kind: ReactionType, is_added: bool) {
    let info = message
        .interaction_info
        .get_or_insert_with(Default::default);
    let list = &mut info
        .reactions
        .get_or_insert_with(Default::default)
        .reactions;
    for reaction in list.iter_mut().filter(|it| it.is_chosen) {
        reaction.is_chosen = false;
        reaction.total_count -= 1;
    }
    if is_added {
        match list.iter_mut().find(|it| it.r#type == kind) {
            Some(reaction) => {
                reaction.is_chosen = true;
                reaction.total_count += 1;
            }
            None => list.push(t::MessageReaction {
                r#type: kind,
                total_count: 1,
                is_chosen: true,
                used_sender_id: None,
                recent_sender_ids: Vec::new(),
            }),
        }
    }
    list.retain(|it| it.total_count > 0);
}

fn burst() -> Value {
    let mut sticker = extras::picture_sticker(991, 0);
    sticker["format"] = json!({"@type":"stickerFormatTgs"});
    sticker["sticker"] = filed(asset("ring.tgs"), 99501);
    sticker
}

/// What a message shows once it is sent.
fn sent(input: &Value, id: i64) -> Option<MessageContent> {
    let caption: t::FormattedText = read(&input["caption"]).unwrap_or_else(|| plain(""));
    let show_caption_above_media = input["show_caption_above_media"] == true;
    let has_spoiler = input["has_spoiler"] == true;
    let size = |it: &Value| (number(it, "width") as i32, number(it, "height") as i32);
    Some(match input["@type"].as_str()? {
        "inputMessageText" => MessageContent::MessageText(t::MessageText {
            text: read(&input["text"])?,
            link_preview: None,
            link_preview_options: None,
        }),
        "inputMessagePhoto" => {
            let it = &input["photo"];
            let (width, height) = size(it);
            MessageContent::MessagePhoto(t::MessagePhoto {
                photo: t::Photo {
                    sizes: vec![t::PhotoSize {
                        r#type: "x".into(),
                        photo: file_of(&it["photo"]),
                        width,
                        height,
                        progressive_sizes: vec![],
                    }],
                    ..Default::default()
                },
                video: None,
                caption,
                show_caption_above_media,
                has_spoiler,
                is_secret: false,
            })
        }
        "inputMessageVideo" => {
            let it = &input["video"];
            let (width, height) = size(it);
            MessageContent::MessageVideo(t::MessageVideo {
                video: t::Video {
                    duration: number(it, "duration") as i32,
                    width,
                    height,
                    file_name: file_name(&it["video"]),
                    mime_type: "video/mp4".into(),
                    has_stickers: false,
                    supports_streaming: true,
                    minithumbnail: None,
                    thumbnail: thumbnail_of(it),
                    video: file_of(&it["video"]),
                },
                alternative_videos: vec![],
                storyboards: vec![],
                cover: None,
                start_timestamp: 0,
                caption,
                show_caption_above_media,
                has_spoiler,
                is_secret: false,
            })
        }
        "inputMessageAnimation" => {
            let it = &input["animation"];
            let (width, height) = size(it);
            MessageContent::MessageAnimation(t::MessageAnimation {
                animation: t::Animation {
                    duration: number(it, "duration") as i32,
                    width,
                    height,
                    file_name: file_name(&it["animation"]),
                    mime_type: "video/mp4".into(),
                    has_stickers: false,
                    minithumbnail: None,
                    thumbnail: thumbnail_of(it),
                    animation: file_of(&it["animation"]),
                },
                caption,
                show_caption_above_media,
                has_spoiler,
                is_secret: false,
            })
        }
        "inputMessageAudio" => {
            let it = &input["audio"];
            MessageContent::MessageAudio(t::MessageAudio {
                audio: t::Audio {
                    duration: number(it, "duration") as i32,
                    title: text(it, "title"),
                    performer: text(it, "performer"),
                    file_name: file_name(&it["audio"]),
                    mime_type: "audio/mpeg".into(),
                    album_cover_minithumbnail: None,
                    album_cover_thumbnail: None,
                    external_album_covers: vec![],
                    audio: file_of(&it["audio"]),
                },
                caption,
            })
        }
        "inputMessageDocument" => {
            let it = &input["document"];
            MessageContent::MessageDocument(t::MessageDocument {
                document: t::Document {
                    file_name: file_name(&it["document"]),
                    mime_type: "application/octet-stream".into(),
                    minithumbnail: None,
                    thumbnail: thumbnail_of(it),
                    document: file_of(&it["document"]),
                },
                caption,
            })
        }
        "inputMessageVoiceNote" => {
            let it = &input["voice_note"];
            MessageContent::MessageVoiceNote(t::MessageVoiceNote {
                voice_note: t::VoiceNote {
                    duration: number(it, "duration") as i32,
                    waveform: text(it, "waveform"),
                    mime_type: "audio/ogg".into(),
                    speech_recognition_result: None,
                    voice: file_of(&it["voice_note"]),
                },
                caption,
                is_listened: false,
            })
        }
        "inputMessageVideoNote" => {
            let it = &input["video_note"];
            MessageContent::MessageVideoNote(t::MessageVideoNote {
                video_note: t::VideoNote {
                    duration: number(it, "duration") as i32,
                    waveform: String::new(),
                    length: number(it, "length") as i32,
                    minithumbnail: None,
                    thumbnail: thumbnail_of(it),
                    speech_recognition_result: None,
                    video: file_of(&it["video_note"]),
                },
                is_viewed: false,
                is_secret: false,
            })
        }
        "inputMessageSticker" => {
            let file = number(&input["sticker"]["sticker"], "id");
            sticker_of_file(file).unwrap_or_else(|| still(file as i32))
        }
        "inputMessagePoll" => poll(input, id)?,
        "inputMessageLocation" => MessageContent::MessageLocation(t::MessageLocation {
            location: read(&input["location"])?,
        }),
        "inputMessageContact" => MessageContent::MessageContact(t::MessageContact {
            contact: read(&input["contact"])?,
        }),
        _ => return None,
    })
}

/// The stickers of the sets have the set and their number in the file's id.
fn sticker_of_file(file: i64) -> Option<MessageContent> {
    let sticker = read(&picture_sticker(file / 100, file % 100))?;
    Some(MessageContent::MessageSticker(t::MessageSticker {
        sticker,
        is_premium: false,
    }))
}

fn poll(input: &Value, id: i64) -> Option<MessageContent> {
    let options = input["options"].as_array()?.iter().enumerate();
    let options = options.map(|(at, option)| {
        json!({
            "id":at.to_string(),"text":option["text"],"media":null,"voter_count":0,
            "vote_percentage":0,"recent_voter_ids":[],"is_chosen":false,
            "is_being_chosen":false,"author":null,"addition_date":0
        })
    });
    let quiz = &input["type"];
    let r#type = if quiz["@type"] == "inputPollTypeQuiz" {
        json!({
            "@type":"pollTypeQuiz","correct_option_ids":quiz["correct_option_ids"],
            "explanation":{"text":"","entities":[]},"explanation_media":null
        })
    } else {
        json!({"@type":"pollTypeRegular"})
    };
    let poll = json!({
        "id":id.to_string(),"question":input["question"],"options":options.collect::<Vec<_>>(),
        "total_voter_count":0,"recent_voter_ids":[],"can_get_voters":false,
        "can_see_results":true,"is_anonymous":input["is_anonymous"],
        "allows_multiple_answers":input["allows_multiple_answers"],"allows_revoting":true,
        "members_only":false,"country_codes":[],"option_order":[],"type":r#type,"open_period":0,
        "close_date":0,"is_closed":false,"vote_restriction_reason":null
    });
    Some(MessageContent::MessagePoll(t::MessagePoll {
        poll: read(&poll)?,
        description: plain(""),
        media: None,
        can_add_option: false,
    }))
}

fn reply_to(chat: i64, request: &Value) -> Option<MessageReplyTo> {
    let input = &request["reply_to"];
    let message_id = input["message_id"].as_i64()?;
    let quote = &input["quote"];
    Some(MessageReplyTo::Message(t::MessageReplyToMessage {
        chat_id: input["chat_id"].as_i64().unwrap_or(chat),
        message_id,
        quote: read(&quote["text"]).map(|text| t::TextQuote {
            text,
            rich_texts: vec![],
            position: number(quote, "position") as i32,
            is_manual: true,
        }),
        ..Default::default()
    }))
}

/// Puts a message of the user into a chat; the answer has the id it has while it is on its way.
fn post(
    account: &mut Client,
    chat: i64,
    request: &Value,
    late: &mut Vec<Value>,
    fill: impl FnOnce(&mut t::Message),
) -> t::Message {
    let id = next_id(account, chat);
    let mut message = made_up::message(chat, id, "");
    let me = by(account.me().id);
    let writes_as = account.chats.iter().find(|it| it.id == chat);
    let writes_as = writes_as.and_then(|it| it.message_sender_id.clone());
    message.sender_id = writes_as.unwrap_or(me);
    message.is_outgoing = true;
    message.date = now();
    message.reply_to = reply_to(chat, request);
    message.effect_id = number(&request["options"], "effect_id");
    fill(&mut message);
    account
        .messages
        .entry(chat)
        .or_default()
        .push(message.clone());
    let mut pending = message.clone();
    pending.id += 1;
    pending.sending_state = Some(MessageSendingState::Pending(
        t::MessageSendingStatePending { sending_id: 1 },
    ));
    late.push(v(Update::NewMessage(t::UpdateNewMessage {
        message: pending.clone(),
    })));
    late.push(v(Update::MessageSendSucceeded(
        t::UpdateMessageSendSucceeded {
            message,
            old_message_id: pending.id,
        },
    )));
    late.extend(chat_news(account, chat));
    pending
}

fn list(messages: Vec<t::Message>) -> Value {
    v(Messages::Messages(t::Messages {
        total_count: messages.len() as i32,
        messages: messages.into_iter().map(Some).collect(),
    }))
}

fn content_changed(message: &t::Message) -> Value {
    v(Update::MessageContent(t::UpdateMessageContent {
        chat_id: message.chat_id,
        message_id: message.id,
        new_content: message.content.clone(),
    }))
}

/// `None` for what `answers` knows better.
pub(crate) fn handle(
    account: &mut Client,
    kind: &str,
    request: &Value,
    late: &mut Vec<Value>,
    requests: i64,
) -> Option<Value> {
    let chat = number(request, "chat_id");
    Some(match kind {
        "getChatHistory" if is_lively(chat) => chat_history(account.messages.get(&chat)?, request),
        "sendMessage" => {
            let content = sent(&request["input_message_content"], requests)?;
            let message = post(account, chat, request, late, |it| it.content = content);
            somebody_answers(account, chat, message.id - 1);
            v(Message::Message(message))
        }
        "sendMessageAlbum" => {
            let contents = request["input_message_contents"].as_array()?;
            let mut messages = Vec::new();
            for content in contents.iter().filter_map(|it| sent(it, requests)) {
                messages.push(post(account, chat, request, late, |it| {
                    it.content = content;
                    it.media_album_id = requests;
                }));
            }
            somebody_answers(account, chat, messages.last()?.id - 1);
            list(messages)
        }
        "forwardMessages" => {
            let from = number(request, "from_chat_id");
            let ids = numbers(&request["message_ids"]);
            let originals = account.messages.get(&from)?.iter();
            let originals: Vec<_> = originals
                .filter(|it| ids.contains(&it.id))
                .cloned()
                .collect();
            let is_copy = request["send_copy"] == true;
            let mut messages = Vec::new();
            for original in originals {
                messages.push(post(account, chat, &Value::Null, late, |it| {
                    it.content = original.content;
                    if original.media_album_id != 0 {
                        it.media_album_id = requests;
                    }
                    let origin = match original.sender_id {
                        MessageSender::User(user) => MessageOrigin::User(t::MessageOriginUser {
                            sender_user_id: user.user_id,
                        }),
                        MessageSender::Chat(chat) => {
                            MessageOrigin::Channel(t::MessageOriginChannel {
                                chat_id: chat.chat_id,
                                message_id: original.id,
                                author_signature: String::new(),
                            })
                        }
                    };
                    it.forward_info = (!is_copy).then(|| t::MessageForwardInfo {
                        origin,
                        date: original.date,
                        source: None,
                        public_service_announcement_type: String::new(),
                    });
                }));
            }
            list(messages)
        }
        "getRepliedMessage" => {
            let message = find(account, request)?;
            let Some(MessageReplyTo::Message(reply)) = message.reply_to.clone() else {
                return None;
            };
            let messages = account.messages.get(&reply.chat_id)?;
            let original = messages.iter().find(|it| it.id == reply.message_id)?;
            v(Message::Message(original.clone()))
        }
        "getChatMessageByDate" => {
            let date = number(request, "date") as i32;
            let messages = account.messages.get(&chat)?;
            let at = messages.partition_point(|it| it.date <= date);
            v(Message::Message(messages.get(at.max(1) - 1)?.clone()))
        }
        "getChatMessagePosition" => {
            let id = number(request, "message_id");
            let newer = account.messages.get(&chat)?.iter();
            json!({"@type":"count","count":newer.filter(|it| it.id >= id).count()})
        }
        "searchChatMessages" if is_lively(chat) => search(account.messages.get(&chat)?, request),
        "setPollAnswer" => {
            let chosen = numbers(&request["option_ids"]);
            let message = find(account, request)?;
            let MessageContent::MessagePoll(content) = &mut message.content else {
                return None;
            };
            for (at, option) in content.poll.options.iter_mut().enumerate() {
                let is_chosen = chosen.contains(&(at as i64));
                option.voter_count += i32::from(is_chosen) - i32::from(option.is_chosen);
                option.is_chosen = is_chosen;
            }
            count_votes(&mut content.poll);
            late.push(content_changed(message));
            ok()
        }
        "editMessageText" => {
            let text = read(&request["input_message_content"]["text"])?;
            let message = find(account, request)?;
            message.content = MessageContent::MessageText(t::MessageText {
                text,
                link_preview: None,
                link_preview_options: None,
            });
            message.edit_date = now();
            late.push(content_changed(message));
            late.push(json!({
                "@type":"updateMessageEdited","chat_id":chat,"message_id":message.id,
                "edit_date":message.edit_date,"reply_markup":null
            }));
            v(Message::Message(message.clone()))
        }
        "addMessageReaction" | "removeMessageReaction" if chat != account.me().id => {
            let message = find(account, request)?;
            let kind = read(&request["reaction_type"])?;
            react(message, kind, request["@type"] == "addMessageReaction");
            late.push(v(Update::MessageInteractionInfo(
                t::UpdateMessageInteractionInfo {
                    chat_id: chat,
                    message_id: message.id,
                    interaction_info: message.interaction_info.clone(),
                },
            )));
            ok()
        }
        "getEmojiReaction" => {
            let burst = burst();
            json!({
                "@type":"emojiReaction","emoji":request["emoji"],"title":"","is_active":true,
                "static_icon":burst,"appear_animation":burst,"select_animation":burst,
                "activate_animation":burst,"effect_animation":burst,"around_animation":burst,
                "center_animation":null
            })
        }
        "pinChatMessage" | "unpinChatMessage" => {
            let message = find(account, request)?;
            message.is_pinned = kind == "pinChatMessage";
            late.push(json!({
                "@type":"updateMessageIsPinned","chat_id":chat,"message_id":message.id,
                "is_pinned":message.is_pinned
            }));
            ok()
        }
        "unpinAllChatMessages" => {
            for message in account.messages.get_mut(&chat)? {
                if std::mem::take(&mut message.is_pinned) {
                    late.push(json!({
                        "@type":"updateMessageIsPinned","chat_id":chat,"message_id":message.id,
                        "is_pinned":false
                    }));
                }
            }
            ok()
        }
        "toggleChatIsMarkedAsUnread" => {
            let is_marked = request["is_marked_as_unread"] == true;
            let it = account.chats.iter_mut().find(|it| it.id == chat)?;
            it.is_marked_as_unread = is_marked;
            late.push(json!({
                "@type":"updateChatIsMarkedAsUnread","chat_id":chat,
                "is_marked_as_unread":is_marked
            }));
            ok()
        }
        "viewMessages" => {
            let newest = numbers(&request["message_ids"]).into_iter().max()?;
            let it = account.chats.iter_mut().find(|it| it.id == chat)?;
            if it.unread_count > 0 && newest > it.last_read_inbox_message_id {
                it.last_read_inbox_message_id = newest;
                let messages = account.messages.get(&chat)?.iter();
                let unread = messages
                    .filter(|it| it.id > newest && !it.is_outgoing)
                    .count();
                it.unread_count = unread as i32;
                late.push(json!({
                    "@type":"updateChatReadInbox","chat_id":chat,
                    "last_read_inbox_message_id":newest,"unread_count":unread
                }));
            }
            return None;
        }
        "deleteChatHistory" | "deleteChat" => {
            let messages = account.messages.get_mut(&chat)?;
            let ids: Vec<i64> = messages.drain(..).map(|it| it.id).collect();
            late.push(json!({
                "@type":"updateDeleteMessages","chat_id":chat,"message_ids":ids,
                "is_permanent":true,"from_cache":false
            }));
            if kind == "deleteChat" || request["remove_from_chat_list"] == true {
                let it = account.chats.iter_mut().find(|it| it.id == chat)?;
                for mut position in it.positions.drain(..) {
                    position.order = 0;
                    late.push(v(Update::ChatPosition(t::UpdateChatPosition {
                        chat_id: chat,
                        position,
                    })));
                }
            } else {
                late.extend(chat_news(account, chat));
            }
            ok()
        }
        "recognizeSpeech" => {
            let message = find(account, request)?;
            let result = Some(SpeechRecognitionResult::Text(
                t::SpeechRecognitionResultText {
                    text: "Привіт! Це вигадане голосове повідомлення.".into(),
                },
            ));
            match &mut message.content {
                MessageContent::MessageVoiceNote(it) => {
                    it.voice_note.speech_recognition_result = result;
                }
                MessageContent::MessageVideoNote(it) => {
                    it.video_note.speech_recognition_result = result;
                }
                _ => return None,
            }
            late.push(content_changed(message));
            ok()
        }
        "parseMarkdown" => {
            let mut parsed = v(mark(request["text"]["text"].as_str()?));
            parsed["@type"] = json!("formattedText");
            parsed
        }
        "getTextEntities" => {
            let entities = mark(request["text"].as_str()?).entities;
            json!({"@type":"textEntities","entities":entities})
        }
        "getSupergroupFullInfo" => {
            let id = number(request, "supergroup_id");
            let (about, members) = lively::about(id)?;
            let mut info = slow_info(0.0);
            info["slow_mode_delay"] = json!(0);
            info["description"] = json!(about);
            info["member_count"] = json!(members);
            late.push(json!({
                "@type":"updateSupergroupFullInfo","supergroup_id":id,
                "supergroup_full_info":info
            }));
            info
        }
        "getSavedAnimations" => {
            let removed = numbers(account.options.get("removedClips").unwrap_or(&Value::Null));
            let clips: Vec<_> = (0..9)
                .map(clip)
                .filter(|it| !removed.contains(&number(&it["animation"], "id")))
                .collect();
            json!({"@type":"animations","animations":clips})
        }
        "removeSavedAnimation" => {
            let file = number(&request["animation"], "id");
            let removed = account.options.entry("removedClips".into());
            removed
                .or_insert(json!([]))
                .as_array_mut()?
                .push(file.into());
            ok()
        }
        "getRecentStickers" | "getStickers" => {
            let stickers: Vec<_> = (0..8).map(|at| picture_sticker(900, at)).collect();
            json!({"@type":"stickers","stickers":stickers})
        }
        "getStickerSet" => sticker_set(account, number(request, "set_id")),
        "getUserProfilePhotos" => json!({"@type":"chatPhotos","total_count":0,"photos":[]}),
        "getCustomEmojiStickers" => json!({"@type":"stickers","stickers":[]}),
        "openMessageContent" | "clearAllDraftMessages" | "setBio" | "setName" => ok(),
        _ => return None,
    })
}

fn search(messages: &[t::Message], request: &Value) -> Value {
    let query = text(request, "query").to_lowercase();
    let sender = request["sender_id"]["user_id"].as_i64();
    let from = match number(request, "from_message_id") {
        0 => i64::MAX,
        from => from,
    };
    let limit = number(request, "limit").clamp(1, 100) as usize;
    let filter = request["filter"]["@type"].as_str().unwrap_or_default();
    let fits = |content: &MessageContent| match filter {
        "" | "searchMessagesFilterEmpty" => true,
        "searchMessagesFilterPhotoAndVideo" => matches!(
            content,
            MessageContent::MessagePhoto(_) | MessageContent::MessageVideo(_)
        ),
        "searchMessagesFilterPhoto" => matches!(content, MessageContent::MessagePhoto(_)),
        "searchMessagesFilterVideo" => matches!(content, MessageContent::MessageVideo(_)),
        "searchMessagesFilterAudio" => matches!(content, MessageContent::MessageAudio(_)),
        "searchMessagesFilterDocument" => matches!(content, MessageContent::MessageDocument(_)),
        "searchMessagesFilterAnimation" => matches!(content, MessageContent::MessageAnimation(_)),
        "searchMessagesFilterVoiceNote" => matches!(content, MessageContent::MessageVoiceNote(_)),
        "searchMessagesFilterVoiceAndVideoNote" => matches!(
            content,
            MessageContent::MessageVoiceNote(_) | MessageContent::MessageVideoNote(_)
        ),
        "searchMessagesFilterUrl" => {
            match content {
                MessageContent::MessageText(it) => it.text.entities.iter().any(|it| {
                    matches!(it.r#type, TextEntityType::Url | TextEntityType::TextUrl(_))
                }),
                _ => false,
            }
        }
        _ => false,
    };
    let found: Vec<&t::Message> = messages
        .iter()
        .rev()
        .filter(|it| filter != "searchMessagesFilterPinned" || it.is_pinned)
        .filter(|it| fits(&it.content) || filter == "searchMessagesFilterPinned")
        .filter(|it| sender.is_none() || v(it.sender_id.clone())["user_id"].as_i64() == sender)
        .filter(|it| query.is_empty() || words_of(&it.content).to_lowercase().contains(&query))
        .collect();
    let total_count = found.len() as i32;
    let messages: Vec<t::Message> = found
        .into_iter()
        .filter(|it| it.id < from)
        .take(limit)
        .cloned()
        .collect();
    let next = messages.last().filter(|_| messages.len() == limit);
    let next_from_message_id = next.map_or(0, |it| it.id);
    v(FoundChatMessages::FoundChatMessages(t::FoundChatMessages {
        total_count,
        messages,
        next_from_message_id,
    }))
}

fn words_of(content: &MessageContent) -> String {
    match content {
        MessageContent::MessageText(it) => it.text.text.clone(),
        MessageContent::MessagePhoto(it) => it.caption.text.clone(),
        MessageContent::MessageVideo(it) => it.caption.text.clone(),
        MessageContent::MessagePoll(it) => it.poll.question.text.clone(),
        MessageContent::MessageDocument(it) => it.document.file_name.clone(),
        MessageContent::MessageAudio(it) => format!("{} {}", it.audio.performer, it.audio.title),
        _ => String::new(),
    }
}
