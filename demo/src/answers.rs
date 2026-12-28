//! What each request is answered with.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::*;

const PHONE: &str = "+380000000001";
static WAS_LOGGED_IN: AtomicBool = AtomicBool::new(false);

pub(crate) fn handle(
    c: &mut Client,
    kind: &str,
    r: &Value,
    out: &mut Vec<Value>,
    late: &mut Vec<Value>,
    n: i64,
) -> Value {
    if c.state["@type"] == "authorizationStateClosed" {
        return err(500, "Request aborted");
    }
    match kind {
        "setLogVerbosityLevel"
        | "setDatabaseEncryptionKey"
        | "openChat"
        | "closeChat"
        | "sendChatAction" => ok(),
        "setChatDraftMessage" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let positions = c
                .chats
                .iter()
                .find(|x| x.id == chat)
                .map(|x| json!(x.positions))
                .unwrap_or(json!([]));
            late.push(json!({"@type":"updateChatDraftMessage","chat_id":chat,"draft_message":r["draft_message"],"positions":positions}));
            ok()
        }
        "setTdlibParameters" => {
            c.db = text(r, "database_directory");
            let _ = std::fs::create_dir_all(&c.db);
            match std::fs::read_to_string(c.file())
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            {
                Some(f) => {
                    WAS_LOGGED_IN.store(true, Ordering::Relaxed);
                    c.phone = text(&f, "phone");
                    ready(c, late);
                }
                // Who logs out sees the login; the next start has the account again.
                None if !WAS_LOGGED_IN.swap(true, Ordering::Relaxed) => {
                    c.phone = PHONE.to_owned();
                    ready(c, late);
                }
                None => go(
                    c,
                    json!({"@type":"authorizationStateWaitPhoneNumber"}),
                    late,
                ),
            }
            ok()
        }
        "requestQrCodeAuthentication" => {
            go(
                c,
                json!({"@type":"authorizationStateWaitOtherDeviceConfirmation","link":"tg://login?token=abcdefghijklmnop"}),
                late,
            );
            ok()
        }
        "setAuthenticationPhoneNumber" => {
            c.phone = text(r, "phone_number").replace(' ', "");
            let phone = c.phone.clone();
            go(
                c,
                json!({"@type":"authorizationStateWaitCode","code_info":{"@type":"authenticationCodeInfo","phone_number":phone,"type":{"@type":"authenticationCodeTypeTelegramMessage","length":5},"next_type":null,"timeout":0}}),
                late,
            );
            ok()
        }
        "checkAuthenticationCode" => {
            if r["code"] != "22222" {
                return err(400, "PHONE_CODE_INVALID");
            }
            if account(&c.phone)["password"] != "" {
                let s = c.wait_password();
                go(c, s, late);
            } else {
                ready(c, late);
            }
            ok()
        }
        "checkAuthenticationPassword" => {
            if r["password"] != account(&c.phone)["password"] {
                return err(400, "PASSWORD_HASH_INVALID");
            }
            ready(c, late);
            ok()
        }
        "requestAuthenticationPasswordRecovery" => {
            if account(&c.phone)["email"] == "" {
                return err(400, "PASSWORD_RECOVERY_NA");
            }
            c.recovery_code = Some("123456".into());
            let s = c.wait_password();
            go(c, s, late);
            ok()
        }
        "recoverAuthenticationPassword" => {
            if r["recovery_code"] != "123456" {
                return err(400, "CODE_INVALID");
            }
            let mut a = account(&c.phone);
            a["password"] = r["new_password"].clone();
            a["hint"] = r["new_hint"].clone();
            keep(&c.phone, &a);
            ready(c, late);
            ok()
        }
        "logOut" | "destroy" => {
            let _ = std::fs::remove_file(c.file());
            late.push(auth(json!({"@type":"authorizationStateLoggingOut"})));
            late.push(auth(json!({"@type":"authorizationStateClosing"})));
            go(c, json!({"@type":"authorizationStateClosed"}), late);
            ok()
        }
        "close" => {
            late.push(auth(json!({"@type":"authorizationStateClosing"})));
            go(c, json!({"@type":"authorizationStateClosed"}), late);
            ok()
        }
        "viewMessages" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let ids: Vec<i64> = r["message_ids"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|x| x.as_i64())
                .collect();
            for id in ids {
                seen(c, chat, id, late);
            }
            ok()
        }
        "readAllChatReactions" | "readAllChatMentions" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let l = if kind == "readAllChatMentions" {
                c.ats.get(&chat)
            } else {
                c.hearts.get(&chat)
            }
            .cloned()
            .unwrap_or_default();
            for id in l {
                seen(c, chat, id, late);
            }
            ok()
        }
        "fakeHeart" => {
            let chat = c.chats[r["chat"].as_u64().unwrap() as usize].id;
            let id = r["message"].as_i64().unwrap() * 1048576;
            let l = c.hearts.entry(chat).or_default();
            l.push(id);
            let count = l.len() as i32;
            c.chats
                .iter_mut()
                .find(|x| x.id == chat)
                .unwrap()
                .unread_reaction_count = count;
            late.push(v(Update::MessageUnreadReactions(
                t::UpdateMessageUnreadReactions {
                    chat_id: chat,
                    message_id: id,
                    unread_reactions: vec![heart(chat)],
                    unread_reaction_count: count,
                },
            )));
            ok()
        }
        "searchMessages" | "searchPublicMessagesByTag" => {
            let public = r["@type"] == "searchPublicMessagesByTag";
            let q = text(r, if public { "tag" } else { "query" }).to_lowercase();
            let from: usize = text(r, "offset").parse().unwrap_or(0);
            let kind = r["filter"]["@type"]
                .as_str()
                .unwrap_or("searchMessagesFilterEmpty");
            if !public
                && kind != "searchMessagesFilterEmpty"
                && kind != "searchMessagesFilterPhotoAndVideo"
            {
                return json!({"@type":"foundMessages","total_count":0,"messages":[],"next_offset":""});
            }
            let mut l: Vec<t::Message> = c
                .messages
                .values()
                .flatten()
                .filter(|m| {
                    let words = match &m.content {
                        MessageContent::MessageText(x) => x.text.text.clone(),
                        MessageContent::MessagePhoto(x) => x.caption.text.clone(),
                        _ => String::new(),
                    };
                    !words.is_empty()
                        && words.to_lowercase().contains(&q)
                        && (kind != "searchMessagesFilterPhotoAndVideo"
                            || matches!(m.content, MessageContent::MessagePhoto(_)))
                })
                .cloned()
                .collect();
            l.sort_by_key(|m| (std::cmp::Reverse(m.date), m.id));
            let total = l.len();
            let page: Vec<t::Message> = l.into_iter().skip(from).take(20).collect();
            let next = if from + page.len() < total {
                (from + page.len()).to_string()
            } else {
                String::new()
            };
            json!({"@type":"foundMessages","total_count":total,"messages":page.into_iter().map(v).collect::<Vec<_>>(),"next_offset":next})
        }
        "searchChatMessages" => {
            let chat = r["chat_id"].as_i64().unwrap();
            if r["filter"].is_null()
                || matches!(
                    r["filter"]["@type"].as_str(),
                    Some(
                        "searchMessagesFilterEmpty"
                            | "searchMessagesFilterPhotoAndVideo"
                            | "searchMessagesFilterUrl"
                            | "searchMessagesFilterDocument"
                            | "searchMessagesFilterAudio"
                            | "searchMessagesFilterVoiceNote"
                            | "searchMessagesFilterAnimation"
                    )
                )
            {
                let who = r["sender_id"]["user_id"].as_i64();
                let media = r["filter"]["@type"] == "searchMessagesFilterPhotoAndVideo";
                let none = !media
                    && !r["filter"].is_null()
                    && r["filter"]["@type"] != "searchMessagesFilterEmpty";
                let mut l: Vec<t::Message> = c.messages.get(&chat).cloned().unwrap_or_default();
                let q = text(r, "query");
                l.retain(|m| {
                    !none
                        && (who.is_none() || v(m.sender_id.clone())["user_id"].as_i64() == who)
                        && (!media
                            || matches!(
                                m.content,
                                MessageContent::MessageVideo(_) | MessageContent::MessagePhoto(_)
                            ))
                        && (q.is_empty() || v(m.content.clone()).to_string().contains(&q))
                });
                l.reverse();
                return v(FoundChatMessages::FoundChatMessages(t::FoundChatMessages {
                    total_count: l.len() as i32,
                    messages: l,
                    next_from_message_id: 0,
                }));
            }
            let ids = match r["filter"]["@type"].as_str() {
                Some("searchMessagesFilterUnreadReaction") => c.hearts.get(&chat),
                Some("searchMessagesFilterUnreadMention") => c.ats.get(&chat),
                _ => None,
            }
            .cloned()
            .unwrap_or_default();
            let mut l: Vec<t::Message> = c.messages.get(&chat).cloned().unwrap_or_default();
            l.retain(|m| ids.contains(&m.id));
            l.reverse();
            v(FoundChatMessages::FoundChatMessages(t::FoundChatMessages {
                total_count: l.len() as i32,
                messages: l,
                next_from_message_id: 0,
            }))
        }
        "getMessage" => {
            let chat = r["chat_id"].as_i64().unwrap();
            match c
                .messages
                .get(&chat)
                .and_then(|l| l.iter().find(|m| Some(m.id) == r["message_id"].as_i64()))
            {
                Some(m) => v(Message::Message(m.clone())),
                None => err(404, "Not Found"),
            }
        }
        "setMessageSenderBlockList" => {
            let chat = r["sender_id"]["user_id"].as_i64().unwrap();
            let b = if r["block_list"].is_null() {
                None
            } else {
                Some(BlockList::Main)
            };
            if let Some(x) = c.chats.iter_mut().find(|x| x.id == chat) {
                x.block_list = b.clone();
            }
            late.push(v(Update::ChatBlockList(t::UpdateChatBlockList {
                chat_id: chat,
                block_list: b,
            })));
            ok()
        }
        "toggleChatIsTranslatable" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let on = r["is_translatable"] == true;
            if let Some(x) = c.chats.iter_mut().find(|x| x.id == chat) {
                x.is_translatable = on;
            }
            late.push(v(Update::ChatIsTranslatable(t::UpdateChatIsTranslatable {
                chat_id: chat,
                is_translatable: on,
            })));
            ok()
        }
        "translateMessageText" => {
            let chat = r["chat_id"].as_i64().unwrap();
            if n % 7 == 0 {
                return err(429, "Too Many Requests: retry after 2");
            }
            let l = c.messages.get(&chat).unwrap();
            let m = l
                .iter()
                .find(|m| Some(m.id) == r["message_id"].as_i64())
                .unwrap();
            let k = m.id / 1048576;
            json!({"@type":"formattedText","text":format!("[{}] Переклад повідомлення {k}{}", text(r, "to_language_code"), if k % 3 == 0 { ": тут текст помітно довший за оригінал, щоб рядок став вищим і було видно, чи не стрибає список" } else { "" }),"entities":[]})
        }
        "getInstalledBackgrounds" => {
            json!({"@type":"backgrounds","backgrounds":(0..7).map(|i| papered(i, r["for_dark_theme"] == true)).collect::<Vec<_>>()})
        }
        "setDefaultBackground" => {
            let dark = r["for_dark_theme"] == true;
            let id = r["background"]["background_id"]
                .as_str()
                .and_then(|x| x.parse::<i64>().ok())
                .or(r["background"]["background_id"].as_i64())
                .unwrap_or(0);
            let mut b = papered((id - 900).clamp(0, 6), dark);
            b["id"] = json!(id.to_string());
            b["type"] = r["type"].clone();
            if id == 0 {
                b["document"] = Value::Null;
            }
            late.push(
                json!({"@type":"updateDefaultBackground","for_dark_theme":dark,"background":b}),
            );
            b
        }
        "deleteDefaultBackground" => {
            late.push(json!({"@type":"updateDefaultBackground","for_dark_theme":r["for_dark_theme"],"background":null}));
            ok()
        }
        "setAccentColor" => {
            if r["accent_color_id"].as_i64() == Some(3) {
                return err(400, "PREMIUM_ACCOUNT_REQUIRED");
            }
            ok()
        }
        "getInstalledStickerSets" => {
            let l: Vec<Value> = sets_of(c, "on", &r["sticker_type"])
                .iter()
                .map(|&i| set_info(i, true, false, &r["sticker_type"]))
                .collect();
            json!({"@type":"stickerSets","total_count":l.len(),"sets":l})
        }
        "getArchivedStickerSets" => {
            let from: i64 = r["offset_sticker_set_id"]
                .as_str()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
            let l: Vec<Value> = if from == 0 {
                sets_of(c, "old", &r["sticker_type"])
                    .iter()
                    .map(|&i| set_info(i, false, true, &r["sticker_type"]))
                    .collect()
            } else {
                vec![]
            };
            json!({"@type":"stickerSets","total_count":l.len(),"sets":l})
        }
        "getTrendingStickerSets" => {
            let on = sets_of(c, "on", &r["sticker_type"]);
            let l: Vec<Value> = if r["offset"] == 0 {
                sets_of(c, "new", &r["sticker_type"])
                    .iter()
                    .map(|&i| set_info(i, on.contains(&i), false, &r["sticker_type"]))
                    .collect()
            } else {
                vec![]
            };
            json!({"@type":"trendingStickerSets","total_count":l.len(),"sets":l,"is_premium":false})
        }
        "viewTrendingStickerSets"
        | "removeSavedNotificationSound"
        | "resetAllNotificationSettings" => ok(),
        "reorderInstalledStickerSets" => {
            let k = r["sticker_type"].clone();
            let ids = r["sticker_set_ids"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|x| x.as_str().and_then(|x| x.parse().ok()).or(x.as_i64()))
                .collect();
            keep_sets(c, "on", &k, ids);
            late.push(installed_update(c, &k));
            ok()
        }
        "changeStickerSet" => {
            let id: i64 = r["set_id"]
                .as_str()
                .and_then(|x| x.parse().ok())
                .or(r["set_id"].as_i64())
                .unwrap();
            let k = json!({"@type":if id >= 910 { "stickerTypeCustomEmoji" } else { "stickerTypeRegular" }});
            for (list, on) in [
                ("on", r["is_installed"] == true),
                ("old", r["is_archived"] == true),
            ] {
                let mut l = sets_of(c, list, &k);
                l.retain(|x| *x != id);
                if on {
                    l.insert(0, id);
                }
                keep_sets(c, list, &k, l);
            }
            late.push(installed_update(c, &k));
            ok()
        }
        "setDefaultReactionType" => {
            late.push(
                json!({"@type":"updateDefaultReactionType","reaction_type":r["reaction_type"]}),
            );
            ok()
        }
        "getScopeNotificationSettings" => scope_settings(c, &r["scope"]),
        "setScopeNotificationSettings" => {
            c.options.insert(
                format!("scope{}", r["scope"]["@type"]),
                r["notification_settings"].clone(),
            );
            late.push(json!({"@type":"updateScopeNotificationSettings","scope":r["scope"],"notification_settings":r["notification_settings"]}));
            ok()
        }
        "getChatNotificationSettingsExceptions" => {
            let private = r["scope"]["@type"] == "notificationSettingsScopePrivateChats";
            let ids: Vec<i64> = c
                .chats
                .iter()
                .filter(|x| (x.id > 0) == private && !x.notification_settings.use_default_mute_for)
                .map(|x| x.id)
                .collect();
            json!({"@type":"chats","total_count":ids.len(),"chat_ids":ids})
        }
        "getSavedNotificationSounds" => {
            json!({"@type":"notificationSounds","notification_sounds":tones(c)})
        }
        "getSavedNotificationSound" => {
            let l: Vec<Value> = tones(c)
                .into_iter()
                .filter(|x| x["id"] == r["notification_sound_id"])
                .collect();
            json!({"@type":"notificationSounds","notification_sounds":l})
        }
        "addSavedNotificationSound" => {
            let mut l = tones(c);
            let x = tone(20 + n, "New tone");
            l.insert(0, x.clone());
            c.options.insert("tones".into(), json!(l));
            x
        }
        "searchEmojis" => {
            let q = text(r, "text").to_lowercase();
            let all = [
                ("❤️", "серце"),
                ("💔", "серце розбите"),
                ("💙", "серце синє"),
                ("😀", "smile"),
                ("😄", "smile big"),
                ("🐱", "cat"),
                ("🐱", "cats"),
            ];
            json!({"@type":"emojiKeywords","emoji_keywords":all.iter().filter(|x| x.1.starts_with(&q)).map(|x| json!({"@type":"emojiKeyword","emoji":x.0,"keyword":x.1})).collect::<Vec<_>>()})
        }
        "searchHashtags" => {
            let q = text(r, "prefix");
            let l: Vec<&str> = ["карпати", "кава", "львів"]
                .into_iter()
                .filter(|x| x.starts_with(&q))
                .collect();
            json!({"@type":"hashtags","hashtags":l})
        }
        "searchPublicChats" if text(r, "query") == "new" => {
            let mut ids = vec![];
            for i in 0..9 {
                let mut x = own_channel(-1000000000900 - i, 900 + i, &format!("Newsroom {i}"));
                x.positions = vec![];
                ids.push(x.id);
                out.push(v(Update::NewChat(t::UpdateNewChat { chat: x })));
            }
            json!({"@type":"chats","total_count":9,"chat_ids":ids})
        }
        "searchPublicChat" => {
            if r["username"] == "mountain_news" {
                return v(Chat::Chat(
                    c.chats.iter().find(|x| x.id == NEWS_CH).unwrap().clone(),
                ));
            }
            let u = match text(r, "username").as_str() {
                "gif" => gif_bot(),
                "wiki" => wiki_bot(),
                "places" => places_bot(),
                _ => return err(400, "USERNAME_NOT_OCCUPIED"),
            };
            out.push(v(Update::User(t::UpdateUser { user: u.clone() })));
            let mut x = made_up::private_chat(u.id);
            x.title = u.first_name.clone();
            x.positions.clear();
            if !c.chats.iter().any(|y| y.id == u.id) {
                c.chats.push(x.clone());
                out.push(v(Update::NewChat(t::UpdateNewChat { chat: x.clone() })));
            }
            v(Chat::Chat(x))
        }
        "getRecentInlineBots" => json!({"@type":"users","total_count":0,"user_ids":[]}),
        "searchChatMembers" => {
            let q = text(r, "query").to_lowercase();
            let found: Vec<Value> = [2001i64, 2003, 2004].iter().filter(|id| person(**id).first_name.to_lowercase().starts_with(&q)).map(|id| json!({"@type":"chatMember","member_id":v(by(*id)),"tag":"","inviter_user_id":0,"joined_chat_date":0,"status":{"@type":"chatMemberStatusMember","member_until_date":0}})).collect();
            json!({"@type":"chatMembers","total_count":found.len(),"members":found})
        }
        "getTopChats" if r["category"]["@type"] == "topChatCategoryUsers" => {
            let gone = GONE.lock().unwrap();
            let mut l: Vec<i64> = c
                .chats
                .iter()
                .map(|x| x.id)
                .filter(|i| *i > 0 && !gone.contains(i))
                .collect();
            l.sort();
            json!({"@type":"chats","total_count":l.len(),"chat_ids":l})
        }
        "removeTopChat" => {
            GONE.lock().unwrap().push(r["chat_id"].as_i64().unwrap());
            json!({"@type":"ok"})
        }
        "addRecentlyFoundChat" => {
            let id = r["chat_id"].as_i64().unwrap();
            let mut f = FOUND.lock().unwrap();
            f.retain(|i| *i != id);
            f.insert(0, id);
            json!({"@type":"ok"})
        }
        "removeRecentlyFoundChat" => {
            let id = r["chat_id"].as_i64().unwrap();
            FOUND.lock().unwrap().retain(|i| *i != id);
            json!({"@type":"ok"})
        }
        "clearRecentlyFoundChats" => {
            FOUND.lock().unwrap().clear();
            json!({"@type":"ok"})
        }
        "searchRecentlyFoundChats" => {
            let f = FOUND.lock().unwrap().clone();
            json!({"@type":"chats","total_count":f.len(),"chat_ids":f})
        }
        "getTopChats" if r["category"]["@type"] == "topChatCategoryInlineBots" => {
            out.push(v(Update::User(t::UpdateUser { user: wiki_bot() })));
            json!({"@type":"chats","total_count":1,"chat_ids":[8002]})
        }
        "getInlineQueryResults" => answers(
            r["bot_user_id"].as_i64().unwrap(),
            &text(r, "query"),
            text(r, "offset").parse().unwrap_or(0),
        ),
        "sendInlineQueryResultMessage" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let id = text(r, "result_id");
            let mut m = made_up::message(chat, (100 + n) * 1048576, "Стаття з Вікіпедії");
            m.date = ago(1798350000);
            m.is_outgoing = true;
            m.sender_id = by(c.me().id);
            m.via_bot_user_id = if id.starts_with('g') { 8001 } else { 8002 };
            if let Some(i) = id.strip_prefix('g').and_then(|x| x.parse().ok()) {
                let a: Animation = serde_json::from_value(clip(i)).unwrap();
                let Animation::Animation(a) = a;
                m.content = MessageContent::MessageAnimation(t::MessageAnimation {
                    animation: a,
                    caption: plain(""),
                    show_caption_above_media: false,
                    has_spoiler: false,
                    is_secret: false,
                });
            }
            c.messages.entry(chat).or_default().push(m.clone());
            late.push(v(Update::NewMessage(t::UpdateNewMessage {
                message: m.clone(),
            })));
            v(Message::Message(m))
        }
        "getGroupsInCommon" => {
            json!({"@type":"chats","total_count":2,"chat_ids":if r["offset_chat_id"] == 0 { vec![GROUP, SLOW] } else { vec![] }})
        }
        "getChatEventLog" => event_log(c, r),
        "getMe" => v(User::User(c.me())),
        "getAuthorizationState" => c.state.clone(),
        "getCurrentState" => {
            let mut u = vec![c.my_id(), auth(c.state.clone())];
            if c.state["@type"] == "authorizationStateReady" {
                u.extend(if c.loaded {
                    c.news()
                } else {
                    vec![v(Update::User(t::UpdateUser { user: c.me() }))]
                });
            }
            json!({"@type":"updates","updates":u})
        }
        "loadChats" => {
            if c.loaded || r["chat_list"]["@type"] != "chatListMain" {
                return err(404, "Not Found");
            }
            c.loaded = true;
            out.extend(c.news());
            ok()
        }
        "getChatHistory" => {
            if r["only_local"] == true
                && [ALBUMS, ALBUMS - 1].contains(&r["chat_id"].as_i64().unwrap())
            {
                return v(Messages::Messages(t::Messages {
                    total_count: 0,
                    messages: vec![],
                }));
            }
            for i in 0..300 {
                let mut u = person(2007);
                u.id = 700000 + i;
                out.push(v(Update::User(t::UpdateUser { user: u })));
            }
            for id in 2001..=2006 {
                out.push(v(Update::User(t::UpdateUser { user: person(id) })));
            }
            let from = r["from_message_id"].as_i64().unwrap_or(0);
            let mut l: Vec<t::Message> = c
                .messages
                .get(&r["chat_id"].as_i64().unwrap())
                .cloned()
                .unwrap_or_default();
            let newer = -r["offset"].as_i64().unwrap_or(0);
            let mut above = l.clone();
            above.retain(|m| from != 0 && m.id >= from);
            above.truncate(newer.max(0) as usize);
            l.retain(|m| from == 0 || m.id < from);
            l.extend(above);
            l.reverse();
            if r["chat_id"].as_i64() == Some(ROAD) && newer == 0
                || r["chat_id"].as_i64() == Some(STREAM)
            {
                l.truncate(r["limit"].as_u64().unwrap_or(25) as usize);
            }
            v(Messages::Messages(t::Messages {
                total_count: l.len() as i32,
                messages: l.into_iter().map(Some).collect(),
            }))
        }
        "sendMessage" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let mut m = made_up::message(
                chat,
                (100 + n) * 1048576,
                r["input_message_content"]["text"]["text"]
                    .as_str()
                    .unwrap_or("?"),
            );
            let i = &r["input_message_content"];
            if i["@type"] == "inputMessageVideo" {
                let path = i["video"]["video"]["path"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                let mut f = film(
                    "sent",
                    7100 + n as i32 * 10,
                    i["video"]["width"].as_i64().unwrap_or(0) as i32,
                    i["video"]["height"].as_i64().unwrap_or(0) as i32,
                    i["video"]["duration"].as_i64().unwrap_or(0) as i32,
                );
                f.video.local.path = path;
                if let Some(p) = i["video"]["thumbnail"]["thumbnail"]["path"].as_str() {
                    f.thumbnail.as_mut().unwrap().file.local.path = p.to_owned();
                }
                m = film_message(
                    chat,
                    100 + n,
                    f,
                    i["caption"]["text"].as_str().unwrap_or(""),
                );
            }
            if chat == SLOW {
                late.push(json!({"@type":"updateSupergroupFullInfo","supergroup_id":700,"supergroup_full_info":slow_info(30.0)}));
            }
            m.is_outgoing = true;
            m.date = ago(1798350000);
            m.sender_id = c
                .chats
                .iter()
                .find(|x| x.id == chat)
                .and_then(|x| x.message_sender_id.clone())
                .unwrap_or(by(name_of(&c.phone).0));
            c.messages.entry(chat).or_default().push(m.clone());
            m.effect_id = r["options"]["effect_id"]
                .as_str()
                .and_then(|x| x.parse().ok())
                .or(r["options"]["effect_id"].as_i64())
                .unwrap_or(0);
            if let Some(kept) = c.messages.get_mut(&chat).and_then(|l| l.last_mut()) {
                kept.effect_id = m.effect_id;
            }
            let mut p = m.clone();
            p.id += 1;
            p.sending_state = Some(MessageSendingState::Pending(
                t::MessageSendingStatePending { sending_id: 1 },
            ));
            late.push(v(Update::NewMessage(t::UpdateNewMessage {
                message: p.clone(),
            })));
            late.push(v(Update::MessageSendSucceeded(
                t::UpdateMessageSendSucceeded {
                    message: m,
                    old_message_id: p.id,
                },
            )));
            v(Message::Message(p))
        }
        "fakeReaction" => {
            let chat = ROAD;
            let me = c.me().id;
            let m = c.messages.get_mut(&chat).unwrap().last_mut().unwrap();
            let one = t::MessageReaction {
                r#type: ReactionType::Emoji(t::ReactionTypeEmoji {
                    emoji: "❤".into()
                }),
                total_count: 1,
                is_chosen: true,
                used_sender_id: Some(by(me)),
                recent_sender_ids: vec![by(me)],
            };
            m.interaction_info = Some(t::MessageInteractionInfo {
                view_count: 0,
                forward_count: 0,
                reply_info: None,
                reactions: Some(t::MessageReactions {
                    reactions: vec![one],
                    are_tags: false,
                    paid_reactors: vec![],
                    can_get_added_reactions: true,
                }),
            });
            late.push(v(Update::MessageInteractionInfo(
                t::UpdateMessageInteractionInfo {
                    chat_id: chat,
                    message_id: m.id,
                    interaction_info: m.interaction_info.clone(),
                },
            )));
            ok()
        }
        "fakeMessage" => {
            let chat = c.chats[r["chat"].as_u64().unwrap() as usize].id;
            let (id, date) = c
                .messages
                .get(&chat)
                .and_then(|l| l.last())
                .map_or((0, 0), |m| (m.id, m.date));
            let mut m = made_up::message(chat, id + 1048576, &text(r, "text"));
            m.date = date + 60;
            if chat < 0 {
                m.sender_id = by(2001);
            }
            c.messages.entry(chat).or_default().push(m.clone());
            c.unread += 1;
            let x = c.chats.iter_mut().find(|x| x.id == chat).unwrap();
            x.unread_count += 1;
            x.last_message = Some(m.clone());
            x.positions[0].order = place(Some(&m), x.positions[0].is_pinned);
            late.push(v(Update::NewMessage(t::UpdateNewMessage {
                message: m.clone(),
            })));
            late.push(v(Update::ChatLastMessage(t::UpdateChatLastMessage {
                chat_id: chat,
                last_message: Some(m),
                positions: x.positions.clone(),
            })));
            late.push(v(Update::ChatReadInbox(t::UpdateChatReadInbox {
                chat_id: chat,
                last_read_inbox_message_id: x.last_read_inbox_message_id,
                unread_count: x.unread_count,
            })));
            late.push(c.count());
            ok()
        }
        "fakeRead" => {
            let chat = c.chats[r["chat"].as_u64().unwrap() as usize].id;
            let id = r["message"].as_i64().unwrap() * 1048576;
            c.chats
                .iter_mut()
                .find(|x| x.id == chat)
                .unwrap()
                .last_read_outbox_message_id = id;
            late.push(v(Update::ChatReadOutbox(t::UpdateChatReadOutbox {
                chat_id: chat,
                last_read_outbox_message_id: id,
            })));
            ok()
        }
        "fakeReset" => {
            let mut a = account(&c.phone);
            a["reset"] = json!(0);
            a["password"] = json!("");
            keep(&c.phone, &a);
            ok()
        }
        "getPasswordState" => c.password_state(),
        "setPassword" => {
            let mut a = account(&c.phone);
            if a["password"] != "" && a["password"] != r["old_password"] {
                return err(400, "PASSWORD_HASH_INVALID");
            }
            a["password"] = r["new_password"].clone();
            a["hint"] = r["new_hint"].clone();
            if r["new_password"] == "" {
                a["email"] = json!("");
                c.pending.clear();
            }
            keep(&c.phone, &a);
            if r["set_recovery_email_address"] == true {
                c.pending = text(r, "new_recovery_email_address");
            }
            c.password_state()
        }
        "getRecoveryEmailAddress" => {
            let a = account(&c.phone);
            if a["password"] != r["password"] {
                return err(400, "PASSWORD_HASH_INVALID");
            }
            json!({"@type":"recoveryEmailAddress","recovery_email_address":a["email"]})
        }
        "setRecoveryEmailAddress" => {
            if account(&c.phone)["password"] != r["password"] {
                return err(400, "PASSWORD_HASH_INVALID");
            }
            let e = text(r, "new_recovery_email_address");
            if !e.contains('@') {
                return err(400, "EMAIL_INVALID");
            }
            c.pending = e;
            c.password_state()
        }
        "checkRecoveryEmailAddressCode" => {
            if r["code"] != "123456" {
                return err(400, "CODE_INVALID");
            }
            let mut a = account(&c.phone);
            a["email"] = json!(c.pending);
            keep(&c.phone, &a);
            c.pending.clear();
            c.password_state()
        }
        "resendRecoveryEmailAddressCode" => c.password_state(),
        "cancelRecoveryEmailAddressVerification" => {
            c.pending.clear();
            c.password_state()
        }
        "requestPasswordRecovery" => {
            let a = account(&c.phone);
            if a["email"] == "" {
                return err(400, "PASSWORD_RECOVERY_NA");
            }
            json!({"@type":"emailAddressAuthenticationCodeInfo","email_address_pattern":pattern(a["email"].as_str().unwrap()),"length":6})
        }
        "recoverPassword" => {
            if r["recovery_code"] != "123456" {
                return err(400, "CODE_INVALID");
            }
            let mut a = account(&c.phone);
            a["password"] = r["new_password"].clone();
            a["email"] = json!("");
            a["hint"] = json!("");
            keep(&c.phone, &a);
            c.password_state()
        }
        "resetPassword" => {
            let mut a = account(&c.phone);
            a["reset"] = json!(ago(1798350000) + 7 * 86400);
            keep(&c.phone, &a);
            json!({"@type":"resetPasswordResultPending","pending_reset_date":a["reset"]})
        }
        "cancelPasswordReset" => {
            let mut a = account(&c.phone);
            a["reset"] = json!(0);
            keep(&c.phone, &a);
            ok()
        }
        "getStorageStatisticsFast" => {
            json!({"@type":"storageStatisticsFast","files_size":3_400_000_000i64,"file_count":1200,"database_size":210_000_000i64,"language_pack_database_size":0,"log_size":0})
        }
        "getStorageStatistics" | "optimizeStorage" => {
            let cleared = kind == "optimizeStorage";
            let k = |ty: &str, size: i64, count: i32| json!({"@type":"storageStatisticsByFileType","file_type":{"@type":ty},"size": if cleared && r["file_types"].as_array().is_some_and(|l| l.iter().any(|x| x["@type"] == ty)) { 0 } else { size },"count":count});
            json!({"@type":"storageStatistics","size":3_400_000_000i64,"count":1200,"by_chat":[{"@type":"storageStatisticsByChat","chat_id":0,"size":3_400_000_000i64,"count":1200,"by_file_type":[k("fileTypeVideo",2_100_000_000,40),k("fileTypePhoto",800_000_000,900),k("fileTypeDocument",300_000_000,30),k("fileTypeSticker",150_000_000,200),k("fileTypeVoiceNote",50_000_000,30)]}]})
        }
        "getLocalizationTargetInfo" => {
            json!({"@type":"localizationTargetInfo","language_packs": languages(&c.options)})
        }
        "getLanguagePackInfo" => {
            language(&text(r, "language_pack_id")).unwrap_or(err(400, "LANG_PACK_INVALID"))
        }
        "getLanguagePackStrings" => {
            json!({"@type":"languagePackStrings","strings": []})
        }
        "addCustomServerLanguagePack" => {
            c.options.insert(
                format!("added_{}", text(r, "language_pack_id")),
                json!(true),
            );
            ok()
        }
        "deleteLanguagePack" => {
            c.options
                .remove(&format!("added_{}", text(r, "language_pack_id")));
            ok()
        }
        "setOption" => {
            c.options.insert(text(r, "name"), r["value"].clone());
            late.push(json!({"@type":"updateOption","name":r["name"],"value":r["value"]}));
            ok()
        }
        "getOption" => c
            .options
            .get(r["name"].as_str().unwrap())
            .cloned()
            .unwrap_or(match r["name"].as_str().unwrap() {
                "my_id" => c.my_id()["value"].clone(),
                "is_premium" => json!({"@type":"optionValueBoolean","value":true}),
                "animation_search_bot_username" => {
                    json!({"@type":"optionValueString","value":"gif"})
                }
                "photo_search_bot_username" => json!({"@type":"optionValueString","value":"pic"}),
                "pinned_chat_count_max" => json!({"@type":"optionValueInteger","value":"3"}),
                _ => json!({"@type":"optionValueEmpty"}),
            }),
        "getProxies" => json!({"@type":"addedProxies","proxies":c.proxies}),
        "addProxy" => {
            let p = json!({"@type":"addedProxy","id":n,"last_used_date":0,"is_enabled":r["enable"],"comment":r["comment"],"proxy":r["proxy"]});
            if r["enable"] == true {
                for x in &mut c.proxies {
                    x["is_enabled"] = json!(false);
                }
            }
            c.proxies.retain(|x| x["proxy"] != r["proxy"]);
            c.proxies.push(p.clone());
            p
        }
        "removeProxy" => {
            c.proxies.retain(|x| x["id"] != r["proxy_id"]);
            ok()
        }
        "enableProxy" => {
            for x in &mut c.proxies {
                x["is_enabled"] = json!(x["id"] == r["proxy_id"]);
            }
            ok()
        }
        "disableProxy" => {
            for x in &mut c.proxies {
                x["is_enabled"] = json!(false);
            }
            ok()
        }
        "pingProxy" => {
            if r["proxy"]["server"]
                .as_str()
                .is_some_and(|s| s.contains("bad"))
            {
                err(400, "Failed to connect")
            } else {
                json!({"@type":"seconds","seconds":0.087})
            }
        }
        "getInternalLink" => {
            let p = &r["type"]["proxy"];
            json!({"@type":"httpUrl","url":format!("https://t.me/socks?server={}&port={}", p["server"].as_str().unwrap_or(""), p["port"])})
        }
        "getMessageLinkInfo" => {
            let m = c.messages[&SLOW][2].clone();
            json!({"@type":"messageLinkInfo","is_public":true,"chat_id":SLOW,"topic_id":null,"message":v(m),"media_timestamp":0,"checklist_task_id":0,"poll_option_id":"","for_album":false})
        }
        "getInternalLinkType" => {
            let l = text(r, "link");
            if let Some((_, id)) = l.split_once("t.me/setlanguage/") {
                return json!({"@type":"internalLinkTypeLanguagePack","language_pack_id":id});
            }
            if l.contains("t.me/socks") {
                let get = |k: &str| {
                    l.split(['?', '&'])
                        .find_map(|p| p.strip_prefix(&format!("{k}=")))
                        .unwrap_or("")
                        .to_owned()
                };
                json!({"@type":"internalLinkTypeProxy","proxy":{"@type":"proxy","server":get("server"),"port":get("port").parse::<i32>().unwrap_or(0),"type":{"@type":"proxyTypeSocks5","username":get("user"),"password":get("pass")}}})
            } else if l.starts_with("tg://resolve?domain=") && l.contains("post=") {
                json!({"@type":"internalLinkTypeMessage","url":l})
            } else if let Some(name) = l.strip_prefix("tg://resolve?domain=") {
                json!({"@type":"internalLinkTypePublicChat","chat_username":name,"draft_text":"","open_profile":false,"unpaid_messages_token":""})
            } else if l.starts_with("tg://") {
                json!({"@type":"internalLinkTypeUnknownDeepLink","link":l})
            } else {
                err(404, "Not Found")
            }
        }
        "getCountries" => {
            json!({"@type":"countries","countries":[{"@type":"countryInfo","country_code":"UA","name":"Україна","english_name":"Ukraine","is_hidden":false,"flag_emoji":"🏳","calling_codes":["380"]},{"@type":"countryInfo","country_code":"PL","name":"Polska","english_name":"Poland","is_hidden":false,"flag_emoji":"🏳","calling_codes":["48"]}]})
        }
        "translateText" => {
            json!({"@type":"formattedText","text":format!("[{}] переклад", text(r, "to_language_code")),"entities":[]})
        }
        "getContacts" => {
            serde_json::json!({"@type":"users","total_count":8,"user_ids":[2000,2001,2002,2003,2004,2005,2006,2007]})
        }
        "getUser" => {
            let mut u = made_up::user(r["user_id"].as_i64().unwrap());
            if u.id > 2000 && u.id < 9000 {
                u = person(u.id);
            }
            if u.id == c.me().id {
                u = c.me();
            }
            if u.id == 8001 {
                u = gif_bot();
            }
            if u.id == 8002 {
                u = wiki_bot();
            }
            if u.id == 8003 {
                u = places_bot();
            }
            v(User::User(u))
        }
        "getMessageProperties" => {
            let chat = r["chat_id"].as_i64().unwrap();
            v(MessageProperties::MessageProperties(t::MessageProperties {
                can_get_viewers: chat == GROUP && r["message_id"].as_i64() != Some(1048576),
                can_get_read_date: chat > 0
                    && c.messages[&chat]
                        .iter()
                        .any(|m| Some(m.id) == r["message_id"].as_i64() && m.is_outgoing),
                can_get_link: chat == SLOW,
                can_get_media_timestamp_links: false,
                can_report_chat: chat == SLOW,
                can_be_edited: chat != SLOW,
                can_edit_media: true,
                can_be_deleted_only_for_self: true,
                can_be_deleted_for_all_users: true,
                can_be_forwarded: true,
                can_be_copied: true,
                can_be_replied: true,
                can_be_replied_in_another_chat: true,
                can_be_saved: true,
                ..Default::default()
            }))
        }
        "getMessageLocally" => {
            let chat = r["chat_id"].as_i64().unwrap();
            match c
                .messages
                .get(&chat)
                .and_then(|l| l.iter().find(|m| Some(m.id) == r["message_id"].as_i64()))
            {
                Some(m) => v(Message::Message(m.clone())),
                None => err(404, "Not Found"),
            }
        }
        "getMessageViewers" => {
            let k = viewers_of(r["message_id"].as_i64().unwrap() / 1048576);
            json!({"@type":"messageViewers","viewers":(0..k).map(|i| json!({"@type":"messageViewer","user_id":2001 + i,"view_date":i64::from(ago(1798303000)) + i})).collect::<Vec<_>>()})
        }
        "getMessageAddedReactions" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let m = c.messages[&chat]
                .iter()
                .find(|m| Some(m.id) == r["message_id"].as_i64())
                .unwrap()
                .clone();
            let mut all = vec![];
            for x in m.interaction_info.unwrap().reactions.unwrap().reactions {
                for i in 0..x.total_count as i64 {
                    let who =
                        x.recent_sender_ids
                            .get(i as usize)
                            .cloned()
                            .unwrap_or(by(if chat > 0 {
                                if x.is_chosen && i == 0 {
                                    name_of(&c.phone).0
                                } else {
                                    chat
                                }
                            } else {
                                2004 + i
                            }));
                    all.push(json!({"@type":"addedReaction","type":x.r#type,"sender_id":who,"is_outgoing":false,"date":i64::from(ago(1798303000)) + i}));
                }
            }
            let from: usize = text(r, "offset").parse().unwrap_or(0);
            let end = (from + 100).min(all.len());
            json!({"@type":"addedReactions","total_count":all.len(),"reactions":all[from..end],"next_offset": if end < all.len() { end.to_string() } else { String::new() }})
        }
        "getMessageAvailableReactions" => {
            let l: Vec<Value> = ["👍", "❤", "😁", "🔥", "😢", "🎉", "🤔"].iter().map(|e| json!({"@type":"availableReaction","type":{"@type":"reactionTypeEmoji","emoji":e},"needs_premium":false})).collect();
            json!({"@type":"availableReactions","top_reactions":l,"recent_reactions":[],"popular_reactions":[],"allow_custom_emoji":false,"are_tags":false,"unavailability_reason":null})
        }
        "setPinnedChats" => {
            let ids: Vec<i64> = r["chat_ids"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|x| x.as_i64())
                .collect();
            pin(c, &ids, late);
            ok()
        }
        "toggleChatIsPinned" => {
            let id = r["chat_id"].as_i64().unwrap();
            let mut ids = pinned(c);
            ids.retain(|x| *x != id);
            if r["is_pinned"] == true {
                if ids.len() >= 3 {
                    return err(400, "The maximum number of pinned chats exceeded");
                }
                ids.insert(0, id);
            }
            pin(c, &ids, late);
            ok()
        }
        "getMessageReadDate" => {
            if c.options.get("shown").is_some() || r["message_id"].as_i64() == Some(5 * 1048576) {
                json!({"@type":"messageReadDateRead","read_date":ago(1798350000)})
            } else {
                json!({"@type":"messageReadDateMyPrivacyRestricted"})
            }
        }
        "setReadDatePrivacySettings" => {
            c.options.insert("shown".into(), json!(1));
            ok()
        }
        "getMessageLink" => {
            json!({"@type":"messageLink","link":"https://t.me/c/700/1","is_public":false})
        }
        "getRepliedMessage" => {
            let chat = r["chat_id"].as_i64().unwrap();
            v(Message::Message(c.messages[&chat][0].clone()))
        }
        "getFavoriteStickers" => {
            json!({"@type":"stickers","stickers":FAVORITES.lock().unwrap().clone()})
        }
        "deleteMessages" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let ids: Vec<i64> = r["message_ids"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|x| x.as_i64())
                .collect();
            if let Some(l) = c.messages.get_mut(&chat) {
                l.retain(|m| !ids.contains(&m.id));
            }
            late.push(json!({"@type":"updateDeleteMessages","chat_id":chat,"message_ids":ids,"is_permanent":true,"from_cache":false}));
            ok()
        }
        "fakePremium" => {
            let mut u = c.me();
            u.is_premium = true;
            late.push(v(Update::User(t::UpdateUser { user: u })));
            ok()
        }
        "markChecklistTasksAsDone" => {
            let (chat, id) = (
                r["chat_id"].as_i64().unwrap(),
                r["message_id"].as_i64().unwrap(),
            );
            let me = c.me().id;
            let has = |k: &str, id: i32| {
                r[k].as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x.as_i64() == Some(id as i64))
            };
            let m = c
                .messages
                .get_mut(&chat)
                .unwrap()
                .iter_mut()
                .find(|m| m.id == id)
                .unwrap();
            if let MessageContent::MessageChecklist(l) = &mut m.content {
                for t in &mut l.list.tasks {
                    if has("marked_as_done_task_ids", t.id) {
                        t.completion_date = ago(1798300000);
                        t.completed_by = Some(by(me));
                    }
                    if has("marked_as_not_done_task_ids", t.id) {
                        t.completion_date = 0;
                        t.completed_by = None;
                    }
                }
            }
            late.push(v(Update::MessageContent(t::UpdateMessageContent {
                chat_id: chat,
                message_id: id,
                new_content: m.content.clone(),
            })));
            ok()
        }
        "getCallbackQueryAnswer" => {
            json!({"@type":"callbackQueryAnswer","text":"","show_alert":false,"url":"https://example.com/lumberjack"})
        }
        "addFavoriteSticker" => {
            let id = r["sticker"]["id"].clone();
            let mut all = FAVORITES.lock().unwrap();
            let mut one = picture_sticker(900, 1);
            one["sticker"]["id"] = id;
            all.insert(0, one);
            late.push(json!({"@type":"updateFavoriteStickers","sticker_ids":all.iter().map(|x| x["sticker"]["id"].clone()).collect::<Vec<_>>()}));
            ok()
        }
        "removeFavoriteSticker" => {
            let mut all = FAVORITES.lock().unwrap();
            all.retain(|x| x["sticker"]["id"] != r["sticker"]["id"]);
            late.push(json!({"@type":"updateFavoriteStickers","sticker_ids":all.iter().map(|x| x["sticker"]["id"].clone()).collect::<Vec<_>>()}));
            ok()
        }
        // A new file takes forever, and an edit with a known one ends that, as in TDLib.
        "editMessageMedia" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let mut slow = SLOW_EDIT.lock().unwrap();
            if let Some(extra) = slow.take() {
                let mut e = err(400, "Canceled by new edit message request");
                e["@extra"] = extra;
                out.push(e);
            }
            if r.to_string().contains("inputFileLocal") {
                *slow = Some(r["@extra"].clone());
                Value::Null
            } else {
                match c
                    .messages
                    .get(&chat)
                    .and_then(|l| l.iter().find(|m| Some(m.id) == r["message_id"].as_i64()))
                {
                    Some(m) => v(Message::Message(m.clone())),
                    None => err(404, "Not Found"),
                }
            }
        }
        "editMessageCaption" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let m = c
                .messages
                .get_mut(&chat)
                .unwrap()
                .iter_mut()
                .find(|m| Some(m.id) == r["message_id"].as_i64())
                .unwrap();
            if let MessageContent::MessagePhoto(p) = &mut m.content {
                p.show_caption_above_media = r["show_caption_above_media"].as_bool().unwrap();
                p.caption.text = r["caption"]["text"].as_str().unwrap_or("").into();
            }
            late.push(v(Update::MessageContent(t::UpdateMessageContent {
                chat_id: chat,
                message_id: m.id,
                new_content: m.content.clone(),
            })));
            v(m.clone())
        }
        "stopPoll" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let m = c
                .messages
                .get_mut(&chat)
                .unwrap()
                .iter_mut()
                .find(|m| Some(m.id) == r["message_id"].as_i64())
                .unwrap();
            if let MessageContent::MessagePoll(p) = &mut m.content {
                p.poll.is_closed = true;
            }
            late.push(v(Update::MessageContent(t::UpdateMessageContent {
                chat_id: chat,
                message_id: m.id,
                new_content: m.content.clone(),
            })));
            ok()
        }
        "reportChat" => {
            if r["option_id"] == "" {
                json!({"@type":"reportChatResultOptionRequired","title":"What is wrong with this message?","options":[{"@type":"reportOption","id":"c3BhbQ==","text":"Spam"},{"@type":"reportOption","id":"b3RoZXI=","text":"Something else"},{"@type":"reportOption","id":"dmlv","text":"Violence"}]})
            } else if r["option_id"] == "b3RoZXI=" && r["text"] == "" {
                json!({"@type":"reportChatResultTextRequired","option_id":"b3RoZXI=","is_optional":false})
            } else {
                json!({"@type":"reportChatResultOk"})
            }
        }
        "toggleChatFolderTags" => {
            TAGS.store(
                r["are_tags_enabled"] == true,
                std::sync::atomic::Ordering::Relaxed,
            );
            fold(c, late);
            ok()
        }
        "getNetworkStatistics" => {
            let e = |k: &str, s: i64, g: i64| json!({"@type":"networkStatisticsEntryFile","file_type":if k.is_empty() { Value::Null } else { json!({"@type":k}) },"network_type":{"@type":"networkTypeWiFi"},"sent_bytes":s,"received_bytes":g});
            json!({"@type":"networkStatistics","since_date":1797000000,"entries":[e("fileTypePhoto", 18_400_000, 912_000_000), e("fileTypeVideo", 240_000_000, 7_300_000_000), e("fileTypeVoiceNote", 900_000, 14_000_000), e("fileTypeDocument", 0, 82_000_000), e("", 3_100_000, 41_000_000)]})
        }
        "resetNetworkStatistics" => ok(),
        "canTransferOwnership" => json!({"@type":"canTransferOwnershipResultOk"}),
        "transferChatOwnership" => {
            if r["password"] == "wrong" {
                err(400, "PASSWORD_HASH_INVALID")
            } else {
                ok()
            }
        }
        "getChatMember" => {
            json!({"@type":"chatMember","member_id":r["member_id"],"tag":"","inviter_user_id":0,"joined_chat_date":1700000000,"status":if [2001, 2003, 2006].contains(&r["member_id"]["user_id"].as_i64().unwrap_or(0)) { admin_status() } else { json!({"@type":"chatMemberStatusMember","member_until_date":0}) }})
        }
        "getUserFullInfo" => {
            let mut x: Value = serde_json::from_str(r#"{"@type":"userFullInfo","personal_photo":null,"photo":null,"public_photo":null,"community_id":0,"block_list":null,"can_be_called":false,"supports_video_calls":false,"has_private_calls":false,"has_private_forwards":false,"has_restricted_voice_and_video_note_messages":false,"has_posted_to_profile_stories":false,"has_sponsored_messages_enabled":false,"need_phone_number_privacy_exception":false,"set_chat_background":false,"uses_unofficial_app":false,"bio":null,"birthdate":null,"personal_chat_id":0,"gift_count":0,"group_in_common_count":2,"incoming_paid_message_star_count":0,"outgoing_paid_message_star_count":0,"gift_settings":{"@type":"giftSettings","show_gift_button":false,"accepted_gift_types":{"@type":"acceptedGiftTypes","unlimited_gifts":false,"limited_gifts":false,"upgraded_gifts":false,"gifts_from_channels":false,"premium_subscription":false}},"bot_verification":null,"main_profile_tab":null,"first_profile_audio":null,"rating":null,"pending_rating":null,"pending_rating_date":0,"note":null,"ton_wallet_card":null,"share_theme":null,"business_info":null,"bot_info":null}"#).unwrap();
            x["need_phone_number_privacy_exception"] = json!(r["user_id"] == json!(STRANGER));
            x
        }
        "getSupergroupFullInfo" => {
            let id = r["supergroup_id"].as_i64().unwrap();
            let info = if [850, 700].contains(&id) {
                info_with_statistics()
            } else {
                slow_info(0.0)
            };
            late.push(json!({"@type":"updateSupergroupFullInfo","supergroup_id":id,"supergroup_full_info":info.clone()}));
            info
        }
        "getChatStatistics" => {
            if r["chat_id"] == PEAKS {
                channel_statistics()
            } else {
                group_statistics()
            }
        }
        "getChatBoostStatus" => {
            json!({"@type":"chatBoostStatus","boost_url":"https://t.me/boost/mountain_peaks","applied_slot_ids":[],"level":4,"gift_code_boost_count":3,"boost_count":57,"current_level_boost_count":40,"next_level_boost_count":70,"premium_member_count":5210,"premium_member_percentage":4.1,"prepaid_giveaways":[]})
        }
        "getChatBoosts" => {
            let first = r["offset"].as_str().unwrap_or("").is_empty();
            let ids: Vec<i64> = if first {
                (2001..=2006).collect()
            } else {
                vec![2007, 2008]
            };
            json!({"@type":"foundChatBoosts","total_count":8,"next_offset":if first { "more" } else { "" },"boosts":ids.iter().map(|i| json!({"@type":"chatBoost","id":i.to_string(),"count":if *i == 2002 { 4 } else { 1 },"start_date":1797000000,"expiration_date":1802000000 + *i,"source":match i { 2003 => json!({"@type":"chatBoostSourceGiftCode","user_id":i,"gift_code":"x"}), 2004 => json!({"@type":"chatBoostSourceGiveaway","user_id":0,"gift_code":"","star_count":0,"giveaway_message_id":1,"is_unclaimed":true}), 2005 => json!({"@type":"chatBoostSourceGiveaway","user_id":0,"gift_code":"","star_count":0,"giveaway_message_id":1,"is_unclaimed":false}), _ => json!({"@type":"chatBoostSourcePremium","user_id":i}) }})).collect::<Vec<_>>()})
        }
        "setPinnedSavedMessagesTopics" => {
            let l = r["saved_messages_topic_ids"].clone();
            c.options.insert("savedPins".into(), l.clone());
            for id in l.as_array().unwrap().iter().filter_map(|x| x.as_i64()) {
                late.push(saved_update(c, id));
            }
            ok()
        }
        "getStatisticalGraph" => match text(r, "token").as_str() {
            "join" => stat_graph(
                "line",
                &[("Joined", GREEN, 420.0), ("Left", RED, 190.0)],
                120,
                86400000,
                0.8,
            ),
            _ => stat_graph(
                "step",
                &[("Views", BLUE, 1400.0), ("Shares", GOLD, 9.0)],
                24,
                3600000,
                0.8,
            ),
        },
        "getMessageStatistics" => {
            json!({"@type":"messageStatistics","message_interaction_graph":stat_graph("step", &[("Views", BLUE, 1400.0), ("Shares", GOLD, 9.0)], 72, 3600000, 0.8),"message_reaction_graph":stat_graph("bar", &[("❤", RED, 30.0), ("👍", GOLD, 21.0)], 72, 3600000, 0.8)})
        }
        "getMessagePublicForwards" => {
            json!({"@type":"publicForwards","total_count":3,"forwards":vec![ALBUMS, MINE].into_iter().map(|chat| { let mut m = made_up::message(chat, 2097152, "Forwarded"); m.date = ago(1798200000); m.sender_id = MessageSender::Chat(t::MessageSenderChat { chat_id: chat }); m.interaction_info = reacted(&[("❤", 4, false, &[])]); m.interaction_info.as_mut().unwrap().view_count = 940; json!({"@type":"publicForwardMessage","message":v(m)}) }).collect::<Vec<_>>(),"next_offset":if r["offset"] == "" { "more" } else { "" }})
        }
        "getMessages" => {
            let l = &c.messages[&r["chat_id"].as_i64().unwrap()];
            json!({"@type":"messages","total_count":1,"messages":r["message_ids"].as_array().unwrap().iter().map(|id| l.iter().find(|m| Some(m.id) == id.as_i64()).map_or(Value::Null, |m| v(m.clone()))).collect::<Vec<_>>()})
        }
        "getChatSimilarChatCount" => {
            json!({"@type":"count","count":if r["chat_id"] == PEAKS { 3 } else { 0 }})
        }
        "getChatSimilarChats" => {
            json!({"@type":"chats","total_count":3,"chat_ids":[ALBUMS, MINE, MINE_PAID]})
        }
        "getSupergroup" => slow_group(),
        "getSupergroupMembers" => {
            let ids: Vec<i64> = if r["filter"]["@type"] == "supergroupMembersFilterAdministrators" {
                vec![2001, 2003, 2006]
            } else {
                (2001..=2008).collect()
            };
            json!({"@type":"chatMembers","total_count":ids.len(),"members":ids.iter().map(|i| json!({"@type":"chatMember","member_id":v(by(*i)),"tag":"","inviter_user_id":0,"joined_chat_date":0,"status":if [2001, 2003, 2006].contains(i) { admin_status() } else { json!({"@type":"chatMemberStatusMember","member_until_date":0}) }})).collect::<Vec<_>>()})
        }
        "removeChatActionBar" | "addContact" | "sharePhoneNumber" => {
            let id = r["chat_id"].as_i64().or(r["user_id"].as_i64()).unwrap();
            if let Some(x) = c.chats.iter_mut().find(|x| x.id == id) {
                x.action_bar = None;
            }
            late.push(json!({"@type":"updateChatActionBar","chat_id":id,"action_bar":null}));
            ok()
        }
        "getChatAvailableMessageSenders" => {
            let chat = |id: i64| json!({"@type":"messageSenderChat","chat_id":id});
            json!({"@type":"chatMessageSenders","senders":[{"@type":"chatMessageSender","sender":v(by(name_of(&c.phone).0)),"needs_premium":false},{"@type":"chatMessageSender","sender":chat(SLOW),"needs_premium":false},{"@type":"chatMessageSender","sender":chat(MINE),"needs_premium":false},{"@type":"chatMessageSender","sender":chat(MINE_PAID),"needs_premium":true}]})
        }
        "setChatMessageSender" => {
            let s: MessageSender = serde_json::from_value(r["message_sender_id"].clone()).unwrap();
            if let Some(x) = c
                .chats
                .iter_mut()
                .find(|x| Some(x.id) == r["chat_id"].as_i64())
            {
                x.message_sender_id = Some(s);
            }
            late.push(json!({"@type":"updateChatMessageSender","chat_id":r["chat_id"],"message_sender_id":r["message_sender_id"]}));
            ok()
        }
        "fakeFolders" => {
            *FOLDERS.lock().unwrap() = vec![
                (
                    2,
                    tinted_folder(folder("Friends", &[c.chats[0].id, c.chats[1].id, FILMS]), 5),
                ),
                (
                    3,
                    tinted_folder(folder("Hiking and other trips", &[GROUP, c.chats[0].id]), 3),
                ),
                (
                    4,
                    tinted_folder(folder("Work", &[GROUP, c.chats[0].id, FILMS]), 0),
                ),
                (
                    5,
                    tinted_folder(
                        folder("Навчання", &[c.chats[0].id, c.chats[2].id, GROUP]),
                        1,
                    ),
                ),
                (6, folder("Plain", &[c.chats[1].id])),
            ];
            fold(c, late);
            ok()
        }
        "getChatFolder" => {
            let id = r["chat_folder_id"].as_i64().unwrap() as i32;
            FOLDERS
                .lock()
                .unwrap()
                .iter()
                .find(|f| f.0 == id)
                .map_or(err(404, "Not Found"), |f| f.1.clone())
        }
        "editChatFolder" => {
            let id = r["chat_folder_id"].as_i64().unwrap() as i32;
            if let Some(f) = FOLDERS.lock().unwrap().iter_mut().find(|f| f.0 == id) {
                f.1 = r["folder"].clone();
                f.1["@type"] = json!("chatFolder");
            }
            fold(c, late);
            folder_info(id, &r["folder"])
        }
        "createChatFolder" => {
            let mut l = FOLDERS.lock().unwrap();
            let id = l.iter().map(|f| f.0).max().unwrap_or(1) + 1;
            let mut f = r["folder"].clone();
            f["@type"] = json!("chatFolder");
            l.push((id, f));
            drop(l);
            fold(c, late);
            folder_info(id, &r["folder"])
        }
        "deleteChatFolder" => {
            let id = r["chat_folder_id"].as_i64().unwrap() as i32;
            FOLDERS.lock().unwrap().retain(|f| f.0 != id);
            fold(c, late);
            ok()
        }
        "setChatMessageAutoDeleteTime" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let time = r["message_auto_delete_time"].as_i64().unwrap() as i32;
            if let Some(x) = c.chats.iter_mut().find(|x| x.id == chat) {
                x.message_auto_delete_time = time;
            }
            late.push(json!({"@type":"updateChatMessageAutoDeleteTime","chat_id":chat,"message_auto_delete_time":time}));
            let (id, date) = c
                .messages
                .get(&chat)
                .and_then(|l| l.last())
                .map_or((0, 0), |m| (m.id, m.date));
            let mut m = made_up::message(chat, id + 1048576, "");
            m.date = date + 60;
            m.is_outgoing = true;
            m.content = serde_json::from_value(json!({"@type":"messageChatSetMessageAutoDeleteTime","message_auto_delete_time":time,"from_user_id":0})).unwrap();
            c.messages.entry(chat).or_default().push(m.clone());
            late.push(v(Update::NewMessage(t::UpdateNewMessage { message: m })));
            ok()
        }
        "setChatNotificationSettings" => {
            late.push(json!({"@type":"updateChatNotificationSettings","chat_id":r["chat_id"],"notification_settings":r["notification_settings"]}));
            ok()
        }
        "getChat" => {
            let id = r["chat_id"].as_i64().unwrap();
            match c.chats.iter().find(|x| x.id == id) {
                Some(x) => v(Chat::Chat(x.clone())),
                None => err(404, "Not Found"),
            }
        }
        "loadSavedMessagesTopics" => {
            if c.options.contains_key("savedLoaded") {
                return err(404, "Not Found");
            }
            c.options.insert("savedLoaded".into(), json!(true));
            let me = c.me().id;
            for id in [me, NEWS_CH, HIDDEN, GROUP, me * 10 + 2] {
                out.push(saved_update(c, id));
            }
            ok()
        }
        "getSavedMessagesTopicHistory" => {
            let id = r["saved_messages_topic_id"].as_i64().unwrap();
            let mut l = c.messages.get(&c.me().id).cloned().unwrap_or_default();
            l.retain(|m| saved_in(m) == id);
            let n = l.len() as i32;
            let mut l = page(l, r);
            l.truncate(r["limit"].as_i64().unwrap_or(50) as usize);
            v(Messages::Messages(t::Messages {
                total_count: n,
                messages: l.into_iter().map(Some).collect(),
            }))
        }
        "searchSavedMessages" => {
            let id = r["saved_messages_topic_id"].as_i64().unwrap_or(0);
            let q = text(r, "query").to_lowercase();
            let mut l = c.messages.get(&c.me().id).cloned().unwrap_or_default();
            l.retain(|m| (id == 0 || saved_in(m) == id) && (r["tag"].is_null() || tags_of(m).contains(&r["tag"])) && (q.is_empty() || matches!(&m.content, MessageContent::MessageText(x) if x.text.text.to_lowercase().contains(&q))));
            let n = l.len() as i32;
            let l = page(l, r);
            v(FoundChatMessages::FoundChatMessages(t::FoundChatMessages {
                total_count: n,
                messages: l,
                next_from_message_id: 0,
            }))
        }
        "getSavedMessagesTags" => saved_tags(c, r["saved_messages_topic_id"].as_i64().unwrap_or(0)),
        "setSavedMessagesTagLabel" => {
            let mut names = c
                .options
                .get("tagNames")
                .cloned()
                .unwrap_or(json!({"❤":"Trips"}));
            names[r["tag"]["emoji"].as_str().unwrap()] = r["label"].clone();
            c.options.insert("tagNames".into(), names);
            late.push(json!({"@type":"updateSavedMessagesTags","saved_messages_topic_id":0,"tags":saved_tags(c, 0)}));
            ok()
        }
        "toggleSavedMessagesTopicIsPinned" => {
            let id = r["saved_messages_topic_id"].as_i64().unwrap();
            let mut l: Vec<Value> = c
                .options
                .get("savedPins")
                .and_then(|x| x.as_array().cloned())
                .unwrap_or(vec![json!(NEWS_CH)]);
            l.retain(|x| *x != id);
            if r["is_pinned"] == true {
                l.push(json!(id));
            }
            c.options.insert("savedPins".into(), json!(l));
            late.push(saved_update(c, id));
            ok()
        }
        "deleteSavedMessagesTopicHistory" => {
            let id = r["saved_messages_topic_id"].as_i64().unwrap();
            let me = c.me().id;
            let l = c.messages.get_mut(&me).unwrap();
            let gone: Vec<i64> = l
                .iter()
                .filter(|m| saved_in(m) == id)
                .map(|m| m.id)
                .collect();
            l.retain(|m| saved_in(m) != id);
            late.push(json!({"@type":"updateDeleteMessages","chat_id":me,"message_ids":gone,"is_permanent":true,"from_cache":false}));
            late.push(saved_update(c, id));
            ok()
        }
        "toggleChatViewAsTopics" if r["chat_id"].as_i64() == Some(c.me().id) => {
            late.push(json!({"@type":"updateChatViewAsTopics","chat_id":r["chat_id"],"view_as_topics":r["view_as_topics"]}));
            ok()
        }
        "addMessageReaction" | "removeMessageReaction"
            if r["chat_id"].as_i64() == Some(c.me().id) =>
        {
            let me = c.me().id;
            let e = text(&r["reaction_type"], "emoji");
            let add = kind == "addMessageReaction";
            let Some(m) = c.messages.get_mut(&me).and_then(|l| {
                l.iter_mut()
                    .find(|m| Some(m.id) == r["message_id"].as_i64())
            }) else {
                return err(404, "Not Found");
            };
            let mut l: Vec<String> = tags_of(m)
                .iter()
                .map(|x| text(x, "emoji"))
                .filter(|x| *x != e)
                .collect();
            if add {
                l.push(e);
            }
            let l: Vec<&str> = l.iter().map(|x| x.as_str()).collect();
            m.interaction_info = if l.is_empty() { None } else { tagged(&l) };
            late.push(v(Update::MessageInteractionInfo(
                t::UpdateMessageInteractionInfo {
                    chat_id: me,
                    message_id: m.id,
                    interaction_info: m.interaction_info.clone(),
                },
            )));
            late.push(json!({"@type":"updateSavedMessagesTags","saved_messages_topic_id":0,"tags":saved_tags(c, 0)}));
            ok()
        }
        "getMessageEffect" => {
            let id: i64 = r["effect_id"]
                .as_str()
                .and_then(|x| x.parse().ok())
                .or(r["effect_id"].as_i64())
                .unwrap_or(0);
            let e = [
                "🔥", "👍", "❤", "🎉", "👎", "💩", "😁", "😱", "🤬", "😢", "🤩", "🙏",
            ][(id - 1).rem_euclid(12) as usize];
            let mut burst = picture_sticker(991, id);
            burst["format"] = json!({"@type":"stickerFormatTgs"});
            burst["sticker"] = filed(asset("burst.tgs"), 99500);
            let kind = if id < 20 {
                json!({"@type":"messageEffectTypeEmojiReaction","select_animation":burst,"effect_animation":burst})
            } else {
                let mut p = picture_sticker(900, id % 3);
                p["id"] = json!((99000 + id).to_string());
                p["full_type"] = json!({"@type":"stickerFullTypeRegular","premium_animation":filed(asset("burst.tgs"), 99500)});
                json!({"@type":"messageEffectTypePremiumSticker","sticker":p})
            };
            json!({"@type":"messageEffect","id":id.to_string(),"static_icon":null,"emoji":e,"is_premium":id > 9,"type":kind})
        }
        "fakeEffect" => {
            let chat = r["chat_id"].as_i64().unwrap();
            let mut m = made_up::message(chat, (900 + n) * 1048576, "Congratulations!");
            m.date = ago(1798400000);
            m.effect_id = 4;
            c.messages.entry(chat).or_default().push(m.clone());
            late.push(v(Update::NewMessage(t::UpdateNewMessage { message: m })));
            ok()
        }
        "createPrivateChat" => {
            let id = r["user_id"].as_i64().unwrap();
            if let Some(x) = c.chats.iter().find(|x| x.id == id) {
                return v(Chat::Chat(x.clone()));
            }
            let mut x = made_up::private_chat(id);
            let p = person(id);
            x.title = format!("{} {}", p.first_name, p.last_name);
            x.positions.clear();
            c.chats.push(x.clone());
            out.push(v(Update::NewChat(t::UpdateNewChat { chat: x.clone() })));
            v(Chat::Chat(x))
        }
        "forwardMessages" => json!({"@type":"messages","total_count":0,"messages":[]}),
        _ => rest::handle(c, kind, r),
    }
}
