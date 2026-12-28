//! An account: its chats, folders, tags and themes.

use crate::*;

#[derive(Default, Clone)]
pub(crate) struct Client {
    pub(crate) db: String,
    pub(crate) phone: String,
    pub(crate) state: Value,
    /// The number of the TDLib client.
    pub(crate) id: i32,
    pub(crate) started: bool,
    pub(crate) loaded: bool,
    pub(crate) chats: Vec<t::Chat>,
    pub(crate) messages: HashMap<i64, Vec<t::Message>>,
    pub(crate) unread: i32,
    pub(crate) recovery_code: Option<String>,
    pub(crate) pending: String,
    pub(crate) proxies: Vec<Value>,
    pub(crate) options: HashMap<String, Value>,
    pub(crate) hearts: HashMap<i64, Vec<i64>>,
    pub(crate) ats: HashMap<i64, Vec<i64>>,
}

pub(crate) fn server(phone: &str) -> PathBuf {
    let d = directory().join("server");
    let _ = std::fs::create_dir_all(&d);
    d.join(format!("{}.json", phone.trim_start_matches('+')))
}

pub(crate) fn account(phone: &str) -> Value {
    std::fs::read_to_string(server(phone))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({"password":"","hint":"","email":"","reset":0}))
}

pub(crate) fn keep(phone: &str, v: &Value) {
    std::fs::write(server(phone), v.to_string()).unwrap();
}

pub(crate) fn language(id: &str) -> Option<Value> {
    let (name, native, base, done) = match id {
        "de" => ("German", "Deutsch", "", 1000),
        "es" => ("Spanish", "Español", "", 1000),
        "fr" => ("French", "Français", "", 1000),
        "it" => ("Italian", "Italiano", "", 1000),
        "pl" => ("Polish", "Polski", "", 1000),
        "uk" => ("Ukrainian", "Українська", "", 1000),
        "en" => ("English", "English", "", 1000),
        "myuk" => ("My Ukrainian", "Моя українська", "uk", 870),
        "leer" => ("Empty", "Leer & Co", "de", 0),
        _ => return None,
    };
    let is_official = base.is_empty();
    Some(
        json!({"@type":"languagePackInfo","id":id,"base_language_pack_id":base,"name":name,"native_name":native,"plural_code":if base.is_empty() { id } else { base },"is_official":is_official,"is_rtl":false,"is_beta":false,"is_installed":false,"total_string_count":1000,"translated_string_count":done,"local_string_count":0,"translation_url":format!("https://translations.telegram.org/{id}/")}),
    )
}

pub(crate) fn languages(options: &HashMap<String, Value>) -> Vec<Value> {
    ["en", "fr", "de", "it", "pl", "es", "uk"]
        .iter()
        .filter_map(|id| language(id))
        .chain(
            ["myuk", "leer"]
                .iter()
                .filter(|id| options.contains_key(&format!("added_{id}")))
                .filter_map(|id| language(id)),
        )
        .collect()
}

pub(crate) fn name_of(phone: &str) -> (i64, &'static str, &'static str) {
    match phone.chars().last() {
        Some('1') => (1001, "Anna", "Koval"),
        Some('2') => (1002, "Work", "Account"),
        Some('3') => (1003, "Third", "Person"),
        _ => (1004, "Fourth", "One"),
    }
}

impl Client {
    pub(crate) fn me(&self) -> t::User {
        let (id, a, b) = name_of(&self.phone);
        let mut u = made_up::user(id);
        u.is_premium = false;
        u.accent_color_id = 12;
        u.first_name = a.into();
        u.last_name = b.into();
        u.phone_number = self.phone.trim_start_matches('+').into();
        u
    }
    pub(crate) fn fill(&mut self) {
        if !self.chats.is_empty() {
            return;
        }
        lively::fill(self);
        let (id, name, _) = name_of(&self.phone);
        for (i, who) in ["Emma", "Oleh", "Sofia", "Max"].iter().enumerate() {
            let user = id * 10 + i as i64;
            let mut c = made_up::private_chat(user);
            c.title = who.to_string();
            c.positions[0].order = 100 - i as i64;
            let list: Vec<t::Message> = (1..=6)
                .map(|n| {
                    let mut m =
                        made_up::message(user, n * 1048576, &format!("{who} says {n} to {name}"));
                    m.date = ago(1798300000) + n as i32 * 60;
                    m
                })
                .collect();
            let list = match i {
                0 => german(user),
                1 => pictures(user),
                2 => long(user, self.me().id),
                3 => quotes(user, self.me().id),
                _ => list,
            };
            c.is_translatable = true;
            if i == 2 {
                c.unread_reaction_count = 2;
                c.unread_mention_count = 1;
                self.hearts.insert(user, vec![2 * 1048576, 38 * 1048576]);
                self.ats.insert(user, vec![10 * 1048576]);
            }
            let mut list = list;
            if i == 0 {
                list[29].interaction_info = reacted(&[("😁", 1, true, &[])]);
                list[28].interaction_info = reacted(&[("👍", 2, true, &[])]);
                list[27].interaction_info = reacted(&[("🔥", 1, false, &[])]);
            }
            c.last_message = list.last().cloned();
            c.last_read_inbox_message_id = list.last().unwrap().id;
            self.messages.insert(user, list);
            self.chats.push(c);
        }
        let mut c = made_up::basic_group_chat(500);
        c.id = GROUP;
        c.title = "Hiking Club".into();
        c.positions[0].order = 200;
        let list = group(id);
        c.last_message = list.last().cloned();
        if let Some(m) = c.last_message.as_mut() {
            m.content = pictures(GROUP)[1].content.clone();
        }
        c.last_read_inbox_message_id = list.last().unwrap().id;
        self.messages.insert(GROUP, list);
        self.chats.push(c);
        let mut c = made_up::private_chat(FILMS);
        c.title = "Vira Films".into();
        c.positions[0].order = 190;
        let list = films(id);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        c.last_read_outbox_message_id = c.last_read_inbox_message_id;
        self.messages.insert(FILMS, list);
        self.chats.push(c);
        let mut c = made_up::private_chat(STRANGER);
        c.title = "Vasyl".into();
        c.positions[0].order = 180;
        c.action_bar = Some(ChatActionBar::ReportAddBlock(
            t::ChatActionBarReportAddBlock {
                can_unarchive: false,
                account_info: None,
            },
        ));
        let mut m = made_up::message(STRANGER, 1048576, "Hello, is the bicycle still for sale?");
        m.date = ago(1798300000);
        c.last_message = Some(m.clone());
        if let Some(m) = c.last_message.as_mut() {
            m.content = pictures(STRANGER)[0].content.clone();
        }
        c.last_read_inbox_message_id = m.id;
        self.messages.insert(STRANGER, vec![m]);
        self.chats.push(c);
        let mut c = made_up::private_chat(EMOJI);
        c.title = "Emoji Talk".into();
        c.positions[0].order = 160;
        let mut list = emojis(id);
        let mut one = list.last().unwrap().clone();
        one.id += 1048576;
        one.date += 60;
        one.is_outgoing = false;
        one.sender_id = by(EMOJI);
        one.interaction_info = None;
        one.reply_to = None;
        one.content = still(1);
        list.push(one);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        c.last_read_outbox_message_id = c.last_read_inbox_message_id;
        self.messages.insert(EMOJI, list);
        self.chats.push(c);
        let mut c = made_up::private_chat(SHOP);
        c.title = "Trail Shop".into();
        c.positions[0].order = 196;
        let list = shop(id);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        c.last_read_outbox_message_id = c.last_read_inbox_message_id;
        self.messages.insert(SHOP, list);
        self.chats.push(c);
        let mut c = made_up::basic_group_chat(900);
        c.id = ROAD;
        c.title = "Long Road".into();
        c.positions[0].order = 165;
        let list = road(id);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        c.last_read_outbox_message_id = c.last_read_inbox_message_id;
        self.messages.insert(ROAD, list);
        self.chats.push(c);
        let mut c = made_up::basic_group_chat(950);
        c.id = STREAM;
        c.title = "Photo Stream".into();
        c.positions[0].order = 1;
        let list = stream();
        let read = list[599].id;
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = read;
        self.messages.insert(STREAM, list);
        self.chats.push(c);
        let mut c = own_channel(NEWS_CH, 803, "Mountain News");
        c.positions = made_up::basic_group_chat(9).positions;
        c.positions[0].order = 158;
        let mut list = tags();
        for (n, m) in list.iter_mut().enumerate() {
            m.chat_id = NEWS_CH;
            m.id = (n as i64 + 1) * 1048576;
            m.sender_id = MessageSender::Chat(t::MessageSenderChat { chat_id: NEWS_CH });
            m.is_channel_post = true;
            m.date += 40;
        }
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        self.messages.insert(NEWS_CH, list);
        self.chats.push(c);
        let me = self.me().id;
        let mut c = made_up::private_chat(me);
        c.title = "Saved Messages".into();
        c.positions[0].order = 197;
        let list = saved(me);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        self.messages.insert(me, list);
        self.chats.push(c);
        for (id, title, order, has_caption) in [
            (ALBUMS, "Вісті з гір", 195, true),
            (ALBUMS - 1, "Фото без слів", 194, false),
        ] {
            let mut c = own_channel(id, 804, title);
            c.positions = made_up::basic_group_chat(9).positions;
            c.positions[0].order = order;
            let mut list = vec![made_up::message(id, 1048576, "an older message")];
            for n in 0..3 {
                let mut m = if has_caption {
                    film_message(
                        id,
                        2 + n,
                        film(
                            if n == 1 { "upright" } else { "wide" },
                            7600 + n as i32 * 10,
                            1280,
                            720,
                            12,
                        ),
                        if n == 0 {
                            "Перший сніг на хребті: як виглядає ранок на висоті двох тисяч метрів"
                        } else {
                            ""
                        },
                    )
                } else {
                    let mut m = made_up::message(id, (2 + n) * 1048576, "");
                    m.content = pictures(id)[3 + n as usize].content.clone();
                    if let MessageContent::MessagePhoto(p) = &mut m.content {
                        p.caption = plain("");
                    }
                    m
                };
                m.media_album_id = 900 + (id == ALBUMS) as i64;
                m.date = ago(1798300000);
                m.is_channel_post = true;
                list.push(m);
            }
            for m in &mut list {
                m.chat_id = id;
                m.date = ago(1798300000);
                m.sender_id = MessageSender::Chat(t::MessageSenderChat { chat_id: id });
            }
            c.last_message = list.last().cloned();
            c.last_read_inbox_message_id = list.last().unwrap().id;
            self.messages.insert(id, list);
            self.chats.push(c);
        }
        let mut c = made_up::basic_group_chat(970);
        c.id = -970;
        c.title = "Сусіди".into();
        c.positions[0].order = 199;
        let list = happened(self.me().id);
        c.last_message = list.last().cloned();
        c.last_read_inbox_message_id = list.last().unwrap().id;
        c.last_read_outbox_message_id = c.last_read_inbox_message_id;
        self.messages.insert(-970, list);
        self.chats.push(c);
        for c in &mut self.chats {
            if lively::PINNED_CHATS.contains(&c.id) {
                c.positions[0].is_pinned = true;
            }
        }
        {
            for (n, (title, unread, words)) in [
                ("Книжковий клуб", 4, "Читаємо #книги до п'ятниці"),
                ("Марко", 0, "дякую!"),
                ("Old Flat Hunters", 12, "Two rooms near the park #flats"),
                ("Ірина", 0, "ок"),
                ("Weather Bot", 0, "Rain tomorrow"),
            ]
            .iter()
            .enumerate()
            {
                let id = 7101 + n as i64;
                let mut c = made_up::private_chat(id);
                c.title = title.to_string();
                c.positions[0].order = 90 - n as i64;
                c.positions[0].list = ChatList::Archive;
                let mut m = made_up::message(id, 1048576, words);
                m.date = ago(1798200000) - n as i32 * 9000;
                c.last_message = Some(m.clone());
                c.unread_count = *unread;
                c.last_read_inbox_message_id = if *unread > 0 { 0 } else { m.id };
                self.messages.insert(id, vec![m]);
                self.chats.push(c);
            }
        }
        let mut c = own_channel(PEAKS, 850, "Mountain Peaks");
        c.positions = made_up::basic_group_chat(850).positions;
        c.positions[0].order = 196;
        let l = peak_posts();
        c.last_message = l.last().cloned();
        c.last_read_inbox_message_id = l.last().unwrap().id;
        self.messages.insert(PEAKS, l);
        self.chats.push(c);
        let mut c = made_up::basic_group_chat(700);
        c.id = SLOW;
        c.title = "Slow Talk".into();
        c.message_sender_id = Some(by(self.me().id));
        c.r#type = ChatType::Supergroup(t::ChatTypeSupergroup {
            supergroup_id: 700,
            is_channel: false,
        });
        c.positions[0].order = 170;
        c.permissions = t::ChatPermissions {
            can_send_basic_messages: true,
            can_send_photos: true,
            can_send_videos: true,
            can_send_documents: true,
            can_send_other_messages: true,
            ..Default::default()
        };
        let mut m = made_up::message(SLOW, 1048576, "one message a while, please");
        m.date = ago(1798300000);
        m.sender_id = by(2002);
        c.last_message = Some(m.clone());
        c.last_read_inbox_message_id = m.id;
        let l = tinted(self.me().id, m);
        self.messages.insert(SLOW, l);
        self.chats.push(c);
        for chat in &mut self.chats {
            for position in &mut chat.positions {
                position.order = place(chat.last_message.as_ref(), position.is_pinned);
            }
        }
    }
    pub(crate) fn news(&self) -> Vec<Value> {
        let mut out = vec![v(Update::User(t::UpdateUser { user: self.me() }))];
        out.extend(lively::news());
        out.push(v(Update::User(t::UpdateUser { user: person(2008) })));
        out.push(json!({"@type":"updateSupergroup","supergroup":slow_group()}));
        out.push(json!({"@type":"updateSupergroup","supergroup":own_group(850, 128412)}));
        out.push(json!({"@type":"updateSupergroup","supergroup":own_group(801, 1284)}));
        out.push(json!({"@type":"updateSupergroup","supergroup":own_group(802, 3)}));
        let mut read = own_group(804, 7300);
        read["status"] = json!({"@type":"chatMemberStatusMember","tag":"","member_until_date":0});
        out.push(json!({"@type":"updateSupergroup","supergroup":read}));
        let mut g = own_group(803, 5100);
        g["usernames"] = v(t::Usernames {
            active_usernames: vec!["mountain_news".into()],
            editable_username: "mountain_news".into(),
            ..Default::default()
        });
        g["usernames"]["@type"] = json!("usernames");
        out.push(json!({"@type":"updateSupergroup","supergroup":g}));
        for c in [
            own_channel(MINE, 801, "Carpathian Diary"),
            own_channel(
                MINE_PAID,
                802,
                "A channel with a really very long name that cannot fit",
            ),
        ] {
            out.push(v(Update::NewChat(t::UpdateNewChat { chat: c })));
        }
        for c in &self.chats {
            if c.id < 0 || c.id == self.me().id || lively::is_lively(c.id) {
                out.push(v(Update::NewChat(t::UpdateNewChat { chat: c.clone() })));
                continue;
            }
            let mut u = made_up::user(c.id);
            u.first_name = c.title.clone();
            u.last_name = String::new();
            out.push(v(Update::User(t::UpdateUser { user: u })));
            out.push(v(Update::NewChat(t::UpdateNewChat { chat: c.clone() })));
        }
        out.push(self.count());
        let away: Vec<_> = self
            .chats
            .iter()
            .filter(|c| c.positions.iter().any(|p| p.list == ChatList::Archive))
            .collect();
        out.push(v(Update::UnreadChatCount(t::UpdateUnreadChatCount {
            chat_list: ChatList::Archive,
            total_count: away.len() as i32,
            unread_count: away.iter().filter(|c| c.unread_count > 0).count() as i32,
            unread_unmuted_count: 0,
            marked_as_unread_count: 0,
            marked_as_unread_unmuted_count: 0,
        })));
        let themes: Vec<Value> = ["🏠", "🐥", "⛄", "💎", "👨‍🏫", "🌷", "💜", "🎄", "🎮"].iter().enumerate().map(|(i, e)| json!({"@type":"emojiChatTheme","name":e,"light_settings":theme(i as i64, false),"dark_settings":theme(i as i64, true)})).collect();
        out.push(json!({"@type":"updateEmojiChatThemes","chat_themes":themes}));
        out.push(json!({"@type":"updateAvailableMessageEffects","reaction_effect_ids":(1..=12).map(|i: i32| i.to_string()).collect::<Vec<_>>(),"sticker_effect_ids":(21..=30).map(|i: i32| i.to_string()).collect::<Vec<_>>()}));
        let c = |id: i32, b: i32, l: &[i32]| json!({"@type":"accentColor","id":id,"built_in_accent_color_id":b,"light_theme_colors":l,"dark_theme_colors":l,"min_channel_chat_boost_level":1});
        out.push(json!({"@type":"updateAccentColors","colors":[c(7,0,&[0xE15052,0xF9AE63]),c(8,1,&[0xE0802B,0xFAC534]),c(9,2,&[0xA05FF3,0xF48FFF]),c(12,5,&[0x3391D4,0x7DD3F0]),c(13,6,&[0xDD4371,0xFFBE9F,0xFFFFFF])],"available_accent_color_ids":[5,3,1,0,2,4,6,12,8,7,9,13]}));
        if is_big() {
            crowd(&self.chats, &mut out);
        }
        out
    }
    pub(crate) fn count(&self) -> Value {
        v(Update::UnreadChatCount(t::UpdateUnreadChatCount {
            chat_list: ChatList::Main,
            total_count: self.chats.len() as i32,
            unread_count: self.unread,
            unread_unmuted_count: self.unread,
            marked_as_unread_count: 0,
            marked_as_unread_unmuted_count: 0,
        }))
    }
    pub(crate) fn my_id(&self) -> Value {
        json!({"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":name_of(&self.phone).0.to_string()}})
    }
    pub(crate) fn file(&self) -> PathBuf {
        PathBuf::from(&self.db).join("fake.json")
    }
    pub(crate) fn password_state(&self) -> Value {
        let a = account(&self.phone);
        json!({"@type":"passwordState","has_password":a["password"] != "","password_hint":a["hint"],"has_recovery_email_address":a["email"] != "","has_passport_data":false,"login_email_address_pattern":"","pending_reset_date":a["reset"],"recovery_email_address_code_info": if self.pending.is_empty() { Value::Null } else { json!({"@type":"emailAddressAuthenticationCodeInfo","email_address_pattern":pattern(&self.pending),"length":6}) }})
    }
    pub(crate) fn wait_password(&self) -> Value {
        let a = account(&self.phone);
        json!({"@type":"authorizationStateWaitPassword","password_hint":a["hint"],"has_recovery_email_address":a["email"] != "","has_passport_data":false,"recovery_email_address_pattern": self.recovery_code.as_ref().map_or(String::new(), |_| pattern(a["email"].as_str().unwrap()))})
    }
}

pub(crate) const TINTS: [[i32; 4]; 7] = [
    [0xdbddbb, 0x6ba587, 0xd5d88d, 0x88b884],
    [0xfad0c4, 0xff9a9e, 0xfecfef, 0xf6d365],
    [0x85a5d8, 0xc4d7f2, 0xb8c6db, 0xe3eeff],
    [0xa18cd1, 0xfbc2eb, 0x8ec5fc, 0xe0c3fc],
    [0x84fab0, 0x8fd3f4, 0xa6c0fe, 0xd4fc79],
    [0xf5a3c7, 0xb02f6c, 0xfbe3d4, 0xb8341e],
    [0x2b5876, 0x4e4376, 0x3a6073, 0x16222a],
];

pub(crate) fn admin_status() -> Value {
    let mut x = json!({"@type":"chatMemberStatusAdministrator","can_be_edited":true});
    x["rights"] = v(t::ChatAdministratorRights {
        can_manage_chat: true,
        can_delete_messages: true,
        ..Default::default()
    });
    x
}

pub(crate) fn papered(i: i64, dark: bool) -> Value {
    let n = i % 3;
    json!({"@type":"background","id":(900 + i).to_string(),"is_default":false,"is_dark":dark,"name":format!("p{i}"),"document":{"@type":"document","file_name":"p.svg","mime_type":"image/svg+xml","minithumbnail":null,"thumbnail":null,"document":filed(asset(&format!("pattern{n}.svg")), 8800 + n as i32)},"type":{"@type":"backgroundTypePattern","fill":{"@type":"backgroundFillFreeformGradient","colors":TINTS[i as usize]},"intensity":50,"is_inverted":dark,"is_moving":false}})
}

pub(crate) fn theme(i: i64, dark: bool) -> Value {
    let i = i % 7;
    let t = TINTS[i as usize];
    let accent = [
        0x3a9e5f, 0xe0662b, 0x3b7dd8, 0x7d5fd0, 0x1a9ca8, 0xc2336f, 0x4f6fb5,
    ][i as usize];
    json!({"@type":"themeSettings","base_theme":{"@type":if dark { "builtInThemeNight" } else { "builtInThemeDay" }},"accent_color":accent,"background":papered(i, dark),"outgoing_message_fill":{"@type":"backgroundFillGradient","top_color":t[1],"bottom_color":t[3],"rotation_angle":0},"animate_outgoing_message_fill":false,"has_outgoing_message_accent_color":false,"outgoing_message_accent_color":0})
}

pub(crate) fn saved_in(m: &t::Message) -> i64 {
    match &m.topic_id {
        Some(MessageTopic::SavedMessages(x)) => x.saved_messages_topic_id,
        _ => 0,
    }
}

pub(crate) fn saved_topic(c: &Client, id: i64) -> Value {
    let me = c.me().id;
    let last = c
        .messages
        .get(&me)
        .and_then(|l| l.iter().rev().find(|m| saved_in(m) == id));
    let pins = c
        .options
        .get("savedPins")
        .cloned()
        .unwrap_or(json!([NEWS_CH]));
    let is_pinned = pins.as_array().unwrap().iter().any(|x| x == id);
    let kind = if id == me {
        json!({"@type":"savedMessagesTopicTypeMyNotes"})
    } else if id == HIDDEN {
        json!({"@type":"savedMessagesTopicTypeAuthorHidden"})
    } else {
        json!({"@type":"savedMessagesTopicTypeSavedFromChat","chat_id":id})
    };
    let place = pins
        .as_array()
        .unwrap()
        .iter()
        .position(|x| x == id)
        .unwrap_or(0) as i64;
    let order = last.map_or(0, |m| {
        m.id / 1048576 + if is_pinned { 1000000 - place * 1000 } else { 0 }
    });
    json!({"@type":"savedMessagesTopic","id":id,"type":kind,"is_pinned":is_pinned,"order":order.to_string(),"last_message":last.map(|m| v(m.clone())),"draft_message":null})
}

pub(crate) fn saved_update(c: &Client, id: i64) -> Value {
    json!({"@type":"updateSavedMessagesTopic","topic":saved_topic(c, id)})
}

pub(crate) fn tags_of(m: &t::Message) -> Vec<Value> {
    m.interaction_info
        .as_ref()
        .and_then(|i| i.reactions.as_ref())
        .map_or(vec![], |r| {
            r.reactions.iter().map(|x| v(x.r#type.clone())).collect()
        })
}

pub(crate) fn saved_tags(c: &Client, topic: i64) -> Value {
    let names = c
        .options
        .get("tagNames")
        .cloned()
        .unwrap_or(json!({"❤":"Trips"}));
    let mut l: Vec<(Value, i32)> = vec![];
    for m in c
        .messages
        .get(&c.me().id)
        .into_iter()
        .flatten()
        .filter(|m| topic == 0 || saved_in(m) == topic)
    {
        for x in tags_of(m) {
            match l.iter_mut().find(|y| y.0 == x) {
                Some(y) => y.1 += 1,
                None => l.push((x, 1)),
            }
        }
    }
    l.sort_by_key(|x| -x.1);
    let l: Vec<Value> = l
        .into_iter()
        .map(|(x, n)| {
            let name = if topic == 0 {
                names[x["emoji"].as_str().unwrap()]
                    .as_str()
                    .unwrap_or("")
                    .to_owned()
            } else {
                String::new()
            };
            json!({"@type":"savedMessagesTag","tag":x,"label":name,"count":n})
        })
        .collect();
    json!({"@type":"savedMessagesTags","tags":l})
}

pub(crate) fn go(c: &mut Client, state: Value, late: &mut Vec<Value>) {
    c.state = state.clone();
    late.push(auth(state));
}

pub(crate) fn ready(c: &mut Client, late: &mut Vec<Value>) {
    std::fs::write(c.file(), json!({"phone":c.phone}).to_string()).unwrap();
    c.fill();
    late.push(c.my_id());
    late.push(v(Update::User(t::UpdateUser { user: c.me() })));
    go(c, json!({"@type":"authorizationStateReady"}), late);
}

pub(crate) fn heart(user: i64) -> t::UnreadReaction {
    t::UnreadReaction {
        r#type: ReactionType::Emoji(t::ReactionTypeEmoji {
            emoji: "❤".into()
        }),
        sender_id: MessageSender::User(t::MessageSenderUser { user_id: user }),
        is_big: false,
    }
}

pub(crate) fn seen(c: &mut Client, chat: i64, id: i64, late: &mut Vec<Value>) {
    if let Some(l) = c.hearts.get_mut(&chat)
        && l.contains(&id)
    {
        l.retain(|x| *x != id);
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
                unread_reactions: vec![],
                unread_reaction_count: count,
            },
        )));
    }
    if let Some(l) = c.ats.get_mut(&chat)
        && l.contains(&id)
    {
        l.retain(|x| *x != id);
        let count = l.len() as i32;
        c.chats
            .iter_mut()
            .find(|x| x.id == chat)
            .unwrap()
            .unread_mention_count = count;
        late.push(v(Update::MessageMentionRead(t::UpdateMessageMentionRead {
            chat_id: chat,
            message_id: id,
            unread_mention_count: count,
        })));
    }
}

pub(crate) static FOLDERS: Mutex<Vec<(i32, Value)>> = Mutex::new(Vec::new());

pub(crate) static TAGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn tinted_folder(mut f: Value, color: i32) -> Value {
    f["color_id"] = json!(color);
    f
}

pub(crate) fn folder(name: &str, ids: &[i64]) -> Value {
    let mut f = t::ChatFolder::default();
    f.name.text.text = name.into();
    f.included_chat_ids = ids.to_vec();
    let mut f = v(f);
    f["@type"] = json!("chatFolder");
    f
}

pub(crate) fn folder_info(id: i32, f: &Value) -> Value {
    json!({"@type":"chatFolderInfo","id":id,"name":f["name"],"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":f["color_id"],"is_shareable":true,"has_my_invite_links":false})
}

const FOLDER_NAMES: [&str; 8] = [
    "Робота",
    "Друзі",
    "Родина",
    "Навчання",
    "Подорожі",
    "Музика",
    "Новини",
    "Боти",
];
const FIRST_NAMES: [&str; 20] = [
    "Оксана",
    "Тарас",
    "Emma",
    "Андрій",
    "Соломія",
    "Lucas",
    "Марія",
    "Богдан",
    "Chloe",
    "Юлія",
    "Остап",
    "Noah",
    "Катерина",
    "Матвій",
    "Hanna",
    "Роман",
    "Дарина",
    "Felix",
    "Зоряна",
    "Ігор",
];
const LAST_NAMES: [&str; 20] = [
    "Шевчук",
    "Bauer",
    "Мельник",
    "Novak",
    "Ткаченко",
    "Лисенко",
    "Martin",
    "Бондар",
    "Савчук",
    "Rossi",
    "Гнатюк",
    "Кравець",
    "Silva",
    "Поліщук",
    "Коваль",
    "Weber",
    "Руденко",
    "Мороз",
    "Larsen",
    "Дячук",
];

/// Tells of the folders, and of every chat whose place in one changed.
pub(crate) fn fold(c: &mut Client, late: &mut Vec<Value>) {
    let all = FOLDERS.lock().unwrap().clone();
    late.push(json!({"@type":"updateChatFolders","chat_folders":all.iter().map(|(id, f)| folder_info(*id, f)).collect::<Vec<_>>(),"main_chat_list_position":0,"are_tags_enabled":TAGS.load(std::sync::atomic::Ordering::Relaxed)}));
    for x in &mut c.chats {
        let Some(order) = x.positions.first().map(|p| p.order) else {
            continue;
        };
        for id in 2..20 {
            let list = ChatList::Folder(t::ChatListFolder { chat_folder_id: id });
            let is_in = all.iter().any(|(n, f)| {
                *n == id
                    && ["included_chat_ids", "pinned_chat_ids"].iter().any(|k| {
                        f[*k]
                            .as_array()
                            .is_some_and(|l| l.iter().any(|i| i.as_i64() == Some(x.id)))
                    })
            });
            let was_in = x.positions.iter().any(|p| p.list == list);
            if is_in == was_in {
                continue;
            }
            x.positions.retain(|p| p.list != list);
            let position = t::ChatPosition {
                list,
                order: if is_in { order } else { 0 },
                is_pinned: false,
                source: None,
            };
            if is_in {
                x.positions.push(position.clone());
            }
            late.push(v(Update::ChatPosition(t::UpdateChatPosition {
                chat_id: x.id,
                position,
            })));
        }
    }
}

/// Pinned chats come before all others.
const PINNED: i64 = 1 << 40;

/// Where a chat with this last message stands in the list.
pub(crate) fn place(last: Option<&t::Message>, is_pinned: bool) -> i64 {
    let date = last.map_or(1, |message| i64::from(message.date).max(1));
    if is_pinned { PINNED + date } else { date }
}

pub(crate) fn pinned(c: &Client) -> Vec<i64> {
    let mut l: Vec<(i64, i64)> = c
        .chats
        .iter()
        .filter(|x| x.positions.first().is_some_and(|p| p.is_pinned))
        .map(|x| (-x.positions[0].order, x.id))
        .collect();
    l.sort();
    l.into_iter().map(|x| x.1).collect()
}

pub(crate) fn pin(c: &mut Client, ids: &[i64], late: &mut Vec<Value>) {
    for x in &mut c.chats {
        let at = ids.iter().position(|i| *i == x.id);
        let Some(p) = x.positions.first_mut() else {
            continue;
        };
        let (order, on) = match at {
            Some(n) => (PINNED + 100 - n as i64, true),
            None if p.is_pinned => (place(x.last_message.as_ref(), false), false),
            None => continue,
        };
        if (p.order, p.is_pinned) != (order, on) {
            p.order = order;
            p.is_pinned = on;
            late.push(v(Update::ChatPosition(t::UpdateChatPosition {
                chat_id: x.id,
                position: p.clone(),
            })));
        }
    }
}

/// As much as a big account brings at the start.
pub(crate) fn crowd(chats: &[t::Chat], out: &mut Vec<Value>) {
    let faces = ["face0", "face1", "face2", "face3", "face4"];
    for i in 0..4000i64 {
        let mut u = person(2000 + i % 8);
        u.id = 5_000_000 + i;
        out.push(v(Update::User(t::UpdateUser { user: u })));
    }
    let model = chats
        .iter()
        .find(|c| c.id > 0 && c.last_message.is_some())
        .unwrap();
    let folders = BIG_FOLDERS;
    if folders > 0 {
        out.push(json!({"@type":"updateChatFolders","chat_folders":(2..2 + folders).map(|n| folder_info(n, &folder(FOLDER_NAMES[(n - 2) as usize % FOLDER_NAMES.len()], &[]))).collect::<Vec<_>>(),"main_chat_list_position":0,"are_tags_enabled":true}));
    }
    for i in 0..400i64 {
        let id = 3_000_000 + i;
        let mut u = person(2000 + i % 8);
        u.id = id;
        u.first_name = FIRST_NAMES[i as usize % FIRST_NAMES.len()].into();
        u.last_name = LAST_NAMES[i as usize / FIRST_NAMES.len() % LAST_NAMES.len()].into();
        let name = format!("{} {}", u.first_name, u.last_name);
        let mut user = v(Update::User(t::UpdateUser { user: u }));
        let small = filed(
            asset(&format!("{}.jpg", faces[i as usize % 5])),
            70_000 + i as i32,
        );
        let photo = json!({"@type":"chatPhotoInfo","small":small,"big":small,"minithumbnail":null,"has_animation":false,"is_personal":false});
        let mut face = photo.clone();
        face["@type"] = json!("profilePhoto");
        face["id"] = json!((90_000 + i).to_string());
        user["user"]["profile_photo"] = face;
        out.push(user);
        let mut c = model.clone();
        c.id = id;
        c.title = name;
        c.r#type = ChatType::Private(t::ChatTypePrivate { user_id: id });
        c.draft_message = None;
        let mut last = c.last_message.take().unwrap();
        last.chat_id = id;
        last.sender_id = by(id);
        last.date = ago(1798200000) - i as i32 * 600;
        let mut positions = std::mem::take(&mut c.positions);
        positions.truncate(1);
        positions[0].order = place(Some(&last), false);
        positions[0].is_pinned = false;
        positions[0].list = ChatList::Main;
        for n in 2..2 + folders {
            let mut p = positions[0].clone();
            p.list = ChatList::Folder(t::ChatListFolder { chat_folder_id: n });
            positions.push(p);
        }
        let mut chat = v(Update::NewChat(t::UpdateNewChat { chat: c }));
        chat["chat"]["photo"] = photo;
        out.push(chat);
        out.push(json!({"@type":"updateChatLastMessage","chat_id":id,"last_message":v(last),"positions":v(positions)}));
        out.push(json!({"@type":"updateChatReadInbox","chat_id":id,"last_read_inbox_message_id":1048576,"unread_count":i % 3}));
        out.push(json!({"@type":"updateUserStatus","user_id":id,"status":{"@type":"userStatusRecently","by_my_privacy_settings":false}}));
    }
}
