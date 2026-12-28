//! What stands in the smaller chats.

use crate::*;

pub(crate) const PEOPLE: [&str; 8] = [
    "Sofia Melnyk",
    "Danylo Kravets",
    "Iryna Bondar",
    "Marta Shevchuk",
    "Petro Hnatiuk",
    "Olha Lysenko",
    "Yurii Tkach",
    "Nadia Koval",
];

pub(crate) const GROUP: i64 = -500;

pub(crate) fn person(id: i64) -> t::User {
    let mut u = made_up::user(id);
    let (a, b) = PEOPLE[id as usize % 8].split_once(' ').unwrap();
    u.first_name = a.into();
    u.last_name = b.into();
    u.accent_color_id = [5, 0, 9, 13, 4, 2, 8, 6][id as usize % 8];
    if let Some(face) = lively::face(id) {
        u.profile_photo = Some(t::ProfilePhoto {
            id,
            small: face.small,
            big: face.big,
            minithumbnail: None,
            has_animation: false,
            is_personal: false,
        });
    }
    u
}

pub(crate) const PEAKS: i64 = -1000000000850;

pub(crate) const NEWS_CH: i64 = -1000000000803;

pub(crate) const MINE: i64 = -1000000000801;

pub(crate) const MINE_PAID: i64 = -1000000000802;

pub(crate) fn own_channel(id: i64, n: i64, title: &str) -> t::Chat {
    let mut c = made_up::basic_group_chat(n);
    c.id = id;
    c.title = title.into();
    c.r#type = ChatType::Supergroup(t::ChatTypeSupergroup {
        supergroup_id: n,
        is_channel: true,
    });
    c.positions = vec![];
    c
}

pub(crate) fn own_group(n: i64, count: i32) -> Value {
    let mut g = slow_group();
    g["id"] = json!(n);
    g["is_channel"] = json!(true);
    g["member_count"] = json!(count);
    g
}

pub(crate) fn by(id: i64) -> MessageSender {
    MessageSender::User(t::MessageSenderUser { user_id: id })
}

pub(crate) fn reacted(list: &[(&str, i32, bool, &[i64])]) -> Option<t::MessageInteractionInfo> {
    Some(t::MessageInteractionInfo {
        reactions: Some(t::MessageReactions {
            reactions: list
                .iter()
                .map(|&(e, n, mine, who)| t::MessageReaction {
                    r#type: ReactionType::Emoji(t::ReactionTypeEmoji { emoji: e.into() }),
                    total_count: n,
                    is_chosen: mine,
                    used_sender_id: None,
                    recent_sender_ids: who.iter().map(|x| by(*x)).collect(),
                })
                .collect(),
            can_get_added_reactions: true,
            ..Default::default()
        }),
        ..Default::default()
    })
}

pub(crate) fn group(me: i64) -> Vec<t::Message> {
    (1..=8)
        .map(|n| {
            let mut m = made_up::message(
                GROUP,
                n * 1048576,
                [
                    "one reaction, theirs",
                    "3 views",
                    "three reactions, mine too",
                    "five reactions",
                    "one view",
                    "nobody saw it",
                    "130 reactions",
                    "last one",
                ][n as usize - 1],
            );
            m.date = ago(1798300000) + n as i32 * 400;
            m.sender_id = by(2001);
            if n > 1 {
                m.is_outgoing = true;
                m.sender_id = by(me);
            }
            m.interaction_info = match n {
                1 => reacted(&[("👍", 1, false, &[2002])]),
                3 => reacted(&[("❤", 2, true, &[me, 2003]), ("😁", 1, false, &[2004])]),
                4 => reacted(&[
                    ("🔥", 4, false, &[2001, 2002, 2003]),
                    ("👍", 1, true, &[me]),
                ]),
                7 => reacted(&[("👍", 130, false, &[2001, 2002, 2003])]),
                _ => None,
            };
            m
        })
        .collect()
}

pub(crate) const ALBUMS: i64 = -1000000000960;

pub(crate) const FILMS: i64 = 60001;

pub(crate) const STRANGER: i64 = 60002;

pub(crate) const SLOW: i64 = -1000000000700;

pub(crate) fn film(name: &str, id: i32, w: i32, h: i32, secs: i32) -> t::Video {
    let at = |path: String, id: i32| {
        let size = std::fs::metadata(&path).map_or(1, |m| m.len() as i64);
        let mut f = t::File::default();
        f.id = id;
        f.size = size;
        f.local.path = path;
        f.local.is_downloading_completed = true;
        f.local.downloaded_size = size;
        f.remote.is_uploading_completed = true;
        f
    };
    t::Video {
        duration: secs,
        width: w,
        height: h,
        file_name: format!("{name}.mp4"),
        mime_type: "video/mp4".into(),
        has_stickers: false,
        supports_streaming: true,
        minithumbnail: None,
        thumbnail: Some(t::Thumbnail {
            format: ThumbnailFormat::Jpeg,
            width: 320,
            height: 180,
            file: at(asset(&format!("{name}_v.jpg")), id + 1),
        }),
        video: at(asset(&format!("{name}.mp4")), id),
    }
}

pub(crate) fn stamped(text: &str) -> t::FormattedText {
    let mut entities = vec![];
    let l: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < l.len() {
        if l[i].is_ascii_digit() {
            let a = i;
            while i < l.len() && (l[i].is_ascii_digit() || l[i] == ':') {
                i += 1;
            }
            let w: String = l[a..i].iter().collect();
            if let Some((m, s)) = w.split_once(':') {
                entities.push(t::TextEntity {
                    offset: a as i32,
                    length: (i - a) as i32,
                    r#type: TextEntityType::MediaTimestamp(t::TextEntityTypeMediaTimestamp {
                        media_timestamp: m.parse::<i32>().unwrap() * 60 + s.parse::<i32>().unwrap(),
                    }),
                });
            }
        } else {
            i += 1;
        }
    }
    t::FormattedText {
        text: text.into(),
        entities,
    }
}

pub(crate) fn film_message(chat: i64, id: i64, v: t::Video, caption: &str) -> t::Message {
    let mut m = made_up::message(chat, id * 1048576, "");
    m.has_timestamped_media = true;
    m.content = MessageContent::MessageVideo(t::MessageVideo {
        video: v,
        alternative_videos: vec![],
        storyboards: vec![],
        cover: None,
        start_timestamp: 0,
        caption: stamped(caption),
        show_caption_above_media: false,
        has_spoiler: false,
        is_secret: false,
    });
    m
}

pub(crate) fn plain(text: &str) -> t::FormattedText {
    t::FormattedText {
        text: text.into(),
        entities: vec![],
    }
}

pub(crate) fn song(id: i64, file: i32) -> t::Message {
    let f: t::File = serde_json::from_value(filed(asset("song0.mp3"), file)).unwrap();
    let mut m = made_up::message(FILMS, id * 1048576, "");
    m.content = MessageContent::MessageAudio(t::MessageAudio {
        audio: t::Audio {
            duration: 20,
            title: "Обкладинка всередині".into(),
            performer: "Гурт".into(),
            file_name: "covered.mp3".into(),
            mime_type: "audio/mpeg".into(),
            album_cover_minithumbnail: None,
            album_cover_thumbnail: None,
            external_album_covers: vec![],
            audio: f,
        },
        caption: Default::default(),
    });
    m
}

pub(crate) fn films(me: i64) -> Vec<t::Message> {
    let mut l = vec![
        song(3, 7981),
        film_message(
            FILMS,
            1,
            film("wide", 7001, 1280, 720, 40),
            "Start 0:05, the middle 0:20 and the end 0:35",
        ),
        film_message(FILMS, 2, film("upright", 7011, 720, 1280, 12), ""),
    ];
    let mut m = made_up::message(FILMS, 3 * 1048576, "");
    m.content = MessageContent::MessageText(t::MessageText {
        text: stamped("look at 0:12, it is great"),
        link_preview: None,
        link_preview_options: None,
    });
    m.reply_to = Some(MessageReplyTo::Message(t::MessageReplyToMessage {
        chat_id: FILMS,
        message_id: 1048576,
        ..Default::default()
    }));
    l.push(m);
    let mut m = made_up::message(FILMS, 4 * 1048576, "");
    m.is_outgoing = true;
    m.sender_id = by(me);
    let option = |i: &str, x: &str, n: i32| t::PollOption {
        id: i.into(),
        text: plain(x),
        media: None,
        voter_count: n,
        vote_percentage: n * 25,
        recent_voter_ids: vec![],
        is_chosen: false,
        is_being_chosen: false,
        author: None,
        addition_date: 0,
    };
    m.content = MessageContent::MessagePoll(t::MessagePoll {
        poll: t::Poll {
            id: 5,
            question: plain("Which video next?"),
            options: vec![option("0", "Mountains", 3), option("1", "The sea", 1)],
            total_voter_count: 4,
            recent_voter_ids: vec![],
            can_get_voters: false,
            can_see_results: true,
            is_anonymous: true,
            allows_multiple_answers: false,
            allows_revoting: true,
            members_only: false,
            country_codes: vec![],
            option_order: vec![],
            r#type: PollType::Regular,
            open_period: 0,
            close_date: 0,
            is_closed: false,
            vote_restriction_reason: None,
        },
        description: plain(""),
        media: None,
        can_add_option: false,
    });
    l.push(m);
    let mut m = made_up::message(FILMS, 5 * 1048576, "have you seen it?");
    m.is_outgoing = true;
    m.sender_id = by(me);
    l.push(m);
    let film = film("round", 7021, 384, 384, 40);
    let mut m = made_up::message(FILMS, 6 * 1048576, "");
    m.content = MessageContent::MessageVideoNote(t::MessageVideoNote {
        video_note: t::VideoNote {
            duration: 40,
            waveform: String::new(),
            length: 384,
            minithumbnail: None,
            thumbnail: film.thumbnail,
            speech_recognition_result: None,
            video: film.video,
        },
        is_viewed: true,
        is_secret: false,
    });
    l.push(m);
    let body = "Write to help@example.com or call +380441234567.\nMy page: example.com/films, I am @vira_films.\nSend /help or /start@films_bot, see #carpathians, code: make_tea";
    let part = |piece: &str, kind: TextEntityType| {
        let at = body.find(piece).unwrap();
        t::TextEntity {
            offset: at as i32,
            length: piece.len() as i32,
            r#type: kind,
        }
    };
    let mut m = made_up::message(FILMS, 7 * 1048576, "");
    m.content = MessageContent::MessageText(t::MessageText {
        text: t::FormattedText {
            text: body.into(),
            entities: vec![
                part("help@example.com", TextEntityType::EmailAddress),
                part("+380441234567", TextEntityType::PhoneNumber),
                part("example.com/films", TextEntityType::Url),
                part("@vira_films", TextEntityType::Mention),
                part("/help", TextEntityType::BotCommand),
                part("/start@films_bot", TextEntityType::BotCommand),
                part("#carpathians", TextEntityType::Hashtag),
                part("make_tea", TextEntityType::Code),
            ],
        },
        link_preview: None,
        link_preview_options: None,
    });
    l.push(m);
    for (i, m) in l.iter_mut().enumerate() {
        m.date = ago(1798100000) + i as i32 * 30000;
    }
    l
}

pub(crate) fn happened(me: i64) -> Vec<t::Message> {
    let text = |x: &str| {
        MessageContent::MessageText(t::MessageText {
            text: plain(x),
            link_preview: None,
            link_preview_options: None,
        })
    };
    let list = vec![(2001, text("The first message of the chat, which is long enough to be cut when it is pinned later")), (2001, MessageContent::MessageBasicGroupChatCreate(t::MessageBasicGroupChatCreate { title: "Сусіди".into(), member_user_ids: vec![2002] })), (2001, MessageContent::MessageChatAddMembers(t::MessageChatAddMembers { member_user_ids: vec![2002, 2003, me] })), (2001, MessageContent::MessageChatAddMembers(t::MessageChatAddMembers { member_user_ids: vec![me] })), (2004, MessageContent::MessageChatJoinByLink), (2004, text("Hello everyone!")), (2004, text("Glad to be here")), (2004, MessageContent::MessageChatChangeTitle(t::MessageChatChangeTitle { title: "A long new name of the group that needs more than a single line in a narrow window".into() })), (2004, text("How do you like the name?")), (me, text("It is fine")), (me, MessageContent::MessagePinMessage(t::MessagePinMessage { message_id: 1048576 })), (me, text("Pinned it")), (2002, MessageContent::MessageChatSetMessageAutoDeleteTime(t::MessageChatSetMessageAutoDeleteTime { message_auto_delete_time: 604800, from_user_id: 0 })), (2005, MessageContent::MessageChatDeleteMember(t::MessageChatDeleteMember { user_id: 2005 })), (2003, text("Bye")), (2006, MessageContent::MessageChatAddMembers(t::MessageChatAddMembers { member_user_ids: vec![2006] }))];
    list.into_iter()
        .enumerate()
        .map(|(i, (who, content))| {
            let mut m = made_up::message(-970, (i as i64 + 1) * 1048576, "");
            m.sender_id = by(who);
            m.is_outgoing = who == me;
            m.content = content;
            m.date = ago(1798300000) + i as i32 * 40;
            m
        })
        .collect()
}

pub(crate) fn filed(path: String, id: i32) -> Value {
    let size = std::fs::metadata(&path).map_or(1, |m| m.len() as i64);
    let mut f = t::File::default();
    f.id = id;
    f.size = size;
    network::remember(id, &path);
    f.local.path = path;
    f.local.is_downloading_completed = true;
    f.local.downloaded_size = size;
    v(f)
}

pub(crate) const EMOJI: i64 = 60003;

pub(crate) fn emojis(me: i64) -> Vec<t::Message> {
    [
        "👍",
        "Ти бачив?",
        "😂😂",
        "😍 🥰",
        "🇺🇦❤️🔥",
        "👩‍👩‍👧👍🏽🎉😎",
        "😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀",
        "так 👍",
        "❤️",
    ]
    .iter()
    .enumerate()
    .map(|(n, text)| {
        let mut m = made_up::message(EMOJI, (n as i64 + 1) * 1048576, text);
        m.date = ago(1798300000) + n as i32 * 400;
        if n % 3 == 2 {
            m.is_outgoing = true;
            m.sender_id = by(me);
        }
        if n == 3 || n == 5 {
            m.reply_to = Some(MessageReplyTo::Message(t::MessageReplyToMessage {
                chat_id: EMOJI,
                message_id: 2 * 1048576,
                ..Default::default()
            }));
        }
        if n == 8 {
            m.interaction_info = reacted(&[("🔥", 1, true, &[me])]);
        }
        m
    })
    .collect()
}

pub(crate) fn quotes(user: i64, me: i64) -> Vec<t::Message> {
    let part = |text: &str, piece: &str, kind: TextEntityType| {
        let at = text.find(piece).unwrap();
        t::TextEntity {
            offset: text[..at].encode_utf16().count() as i32,
            length: piece.encode_utf16().count() as i32,
            r#type: kind,
        }
    };
    let q = "Перший рядок цитати, досить довгий, щоб перенестися на другий рядок у вузькій бульбашці\nДругий абзац цитати";
    let long = "Розділ перший. Уранці ми вийшли з дому й пішли до станції.\nПотяг запізнювався на годину, тож ми пили каву.\nПотім приїхав автобус.\nУ автобусі було тепло, і всі заснули.\nПрокинулися вже у Львові, під дощем.\nКінець розділу.";
    let code = "fn main() {\n    println!(\"привіт\");\n}";
    let texts: Vec<(String, Vec<(&str, TextEntityType)>)> = vec![
        ("Перший абзац має кілька слів і ще трохи.\nДругий абзац теж тут, подвійне клацання бере слово.\n\nТретій абзац наприкінці.".into(), vec![]),
        (format!("{q}\nЗгоден з цим повністю"), vec![(q, TextEntityType::BlockQuote)]),
        (format!("Ось що пише книжка:\n{long}\nГарно, правда?"), vec![(long, TextEntityType::ExpandableBlockQuote)]),
        (format!("Спробуй так:\n{code}"), vec![(code, TextEntityType::PreCode(t::TextEntityTypePreCode { language: "rust".into() }))]),
        ("Коротка цитата\nок".into(), vec![("Коротка цитата", TextEntityType::BlockQuote)]),
        (format!("{long}"), vec![(long, TextEntityType::ExpandableBlockQuote)]),
    ];
    texts
        .into_iter()
        .enumerate()
        .map(|(n, (text, parts))| {
            let mut m = made_up::message(user, (n as i64 + 1) * 1048576, "");
            m.date = ago(1798300000) + n as i32 * 400;
            if n == 1 || n == 5 {
                m.is_outgoing = true;
                m.sender_id = MessageSender::User(t::MessageSenderUser { user_id: me });
            }
            let entities = parts.into_iter().map(|(p, k)| part(&text, p, k)).collect();
            m.content = MessageContent::MessageText(t::MessageText {
                text: t::FormattedText { text, entities },
                link_preview: None,
                link_preview_options: None,
            });
            m
        })
        .collect()
}

pub(crate) const GERMAN: [&str; 6] = [
    "Wann kommst du heute nach Hause?",
    "Ich habe den Schlüssel wieder im Büro vergessen, kannst du mir bitte aufmachen?",
    "Der Kuchen steht auf dem Tisch in der Küche",
    "Kannst du noch Milch und Brot mitbringen? Der Laden an der Ecke hat bis acht Uhr geöffnet, danach musst du zum Bahnhof fahren.",
    "Danke, das ist sehr nett von dir",
    "Morgen fahren wir mit dem Zug nach Hamburg und bleiben dort bis Sonntag",
];

pub(crate) fn german(user: i64) -> Vec<t::Message> {
    (1..=30)
        .map(|n| {
            let mut m = made_up::message(
                user,
                n * 1048576,
                &format!("{} ({n})", GERMAN[n as usize % 6]),
            );
            m.date = ago(1798300000) + n as i32 * 400;
            m
        })
        .collect()
}

pub(crate) const ROAD: i64 = -900;

pub(crate) fn road(me: i64) -> Vec<t::Message> {
    let first = made_up::message(ROAD, 1048576, "one message a while, please");
    let mut kinds: Vec<t::Message> = long(3001, me).into_iter().take(6).collect();
    kinds.extend(tinted(me, first));
    kinds.extend(pictures(3002));
    kinds.extend(films(me));
    let k = kinds.len();
    (1..=700usize)
        .map(|n| {
            let mut m = if n % 5 < 3 {
                let mut m = made_up::message(
                    ROAD,
                    1,
                    &"Слово про дорогу, погоду й потяг, що запізнився на годину. "
                        .repeat(1 + n * 7 % 6),
                );
                m.sender_id = by(2001 + (n / 3 % 6) as i64);
                m
            } else {
                kinds[(n * 13) % k].clone()
            };
            m.chat_id = ROAD;
            m.id = n as i64 * 1048576;
            m.date = ago(1797000000) + n as i32 * 1700;
            m.reply_to = None;
            m.unread_reactions = vec![];
            m.contains_unread_mention = false;
            m
        })
        .chain(cards())
        .chain(tags())
        .collect()
}

pub(crate) fn tags() -> Vec<t::Message> {
    [
        "Новий маршрут готовий #карпати #похід",
        "Whole album is up: #карпати",
        "Tickets are $TON only, see #карпати@mountain_news",
    ]
    .iter()
    .enumerate()
    .map(|(n, body)| {
        let mut m = made_up::message(ROAD, (900 + n as i64) * 1048576, "");
        m.sender_id = by(2002 + n as i64);
        m.date = ago(1798290000) + n as i32 * 600;
        let mut text = plain(body);
        let u: Vec<u16> = body.encode_utf16().collect();
        let mut i = 0;
        while i < u.len() {
            if u[i] == 35 || u[i] == 36 {
                let mut e = i;
                while e < u.len() && u[e] != 32 && u[e] != 44 {
                    e += 1;
                }
                text.entities.push(t::TextEntity {
                    offset: i as i32,
                    length: (e - i) as i32,
                    r#type: if u[i] == 35 {
                        TextEntityType::Hashtag
                    } else {
                        TextEntityType::Cashtag
                    },
                });
                i = e;
            }
            i += 1;
        }
        m.content = MessageContent::MessageText(t::MessageText {
            text,
            link_preview: None,
            link_preview_options: None,
        });
        m
    })
    .collect()
}

pub(crate) fn cards() -> Vec<t::Message> {
    let bare = |url: &str, site: &str, title: &str, text: &str| {
        preview(url, title, text, 1).map(|mut p| {
            p.site_name = site.into();
            p.show_large_media = false;
            p.has_large_media = false;
            p.r#type = LinkPreviewType::Article(t::LinkPreviewTypeArticle { photo: None });
            p
        })
    };
    let line = "-".repeat(96);
    let tube = format!(
        "How to do the thing in twelve minutes.\n\n{line}\nLinks:\n\nDNS: 45.56.67.85\nor: 151.80.59.238\n\nDNS Host Tool: https://gofile.io/d/5rmqv6k6\n\nHost: https://example.com/elnino/\n\n{line}\nTimestamps:\n{}{line}\nMusic\nOutro",
        (0..40)
            .map(|i| format!("{i}:00 - Part {i}\n"))
            .collect::<String>()
    );
    let short =
        "Links:\nOne: https://example.com/one\n\nTwo\n\nThree\n\n\nFour\n\nFive\nSix\nSeven";
    let talk = "Btw this could lead to logging out and losing data.\nDowngrading is explicitly not supported from this version to any of the older ones, sorry";
    let mut l = vec![];
    let mut add = |who: i64, body: &str, card: Option<t::LinkPreview>, to: Option<i64>| {
        let n = 701 + l.len() as i64;
        let mut m = made_up::message(ROAD, n * 1048576, "");
        m.sender_id = by(who);
        m.date = ago(1797000000) + 700 * 1700 + l.len() as i32 * 30;
        let mut text = plain(body);
        if let Some(at) = body.find("https://") {
            text.entities.push(t::TextEntity {
                offset: at as i32,
                length: (body.len() - at) as i32,
                r#type: TextEntityType::Url,
            });
        }
        m.content = MessageContent::MessageText(t::MessageText {
            text,
            link_preview: card,
            link_preview_options: None,
        });
        m.reply_to = to.map(|id| {
            MessageReplyTo::Message(t::MessageReplyToMessage {
                chat_id: ROAD,
                message_id: id * 1048576,
                ..Default::default()
            })
        });
        l.push(m);
    };
    add(
        2001,
        "https://youtu.be/abc",
        preview(
            "https://youtu.be/abc",
            "A very long video description",
            &tube,
            1,
        )
        .map(|mut p| {
            p.site_name = "YouTube".into();
            p
        }),
        None,
    );
    add(
        2002,
        "https://youtu.be/def",
        bare("https://youtu.be/def", "YouTube", "Short lines", short),
        None,
    );
    add(
        2003,
        "Anyway Ali told about it already, and there were quite a few more words in this message than fit in a quote",
        None,
        Some(702),
    );
    add(
        2004,
        "https://t.me/TelegramiOStalk/230656",
        bare(
            "https://t.me/TelegramiOStalk/230656",
            "Telegram",
            "Ali F in Telegram iOS Talk",
            talk,
        ),
        Some(703),
    );
    add(
        2004,
        "Can downgrade still be done deleting beta version and installing again stable from scratch or is not possible to downgrade in every way?\n(Or uninstalling beta makes us lose our slot?)",
        None,
        Some(703),
    );
    add(2005, "Slot is in TestFlight", None, None);
    l
}

pub(crate) fn long(user: i64, me: i64) -> Vec<t::Message> {
    (1..=40)
        .map(|n| {
            let mut m = made_up::message(
                user,
                n * 1048576,
                &format!("Повідомлення номер {n} про завтрашню поїздку до Львова"),
            );
            m.date = ago(1798300000) + n as i32 * 400;
            if n % 4 == 2 {
                m.is_outgoing = true;
                m.sender_id = MessageSender::User(t::MessageSenderUser { user_id: me });
                if n < 38 {
                    m.edit_date = 1;
                }
            }
            if n == 2 || n == 38 {
                m.unread_reactions = vec![heart(user)];
            }
            if n == 10 {
                m.is_outgoing = false;
                m.sender_id = MessageSender::User(t::MessageSenderUser { user_id: user });
                m.contains_unread_mention = true;
            }
            m
        })
        .collect()
}

pub(crate) fn preview(
    url: &str,
    title: &str,
    text: &str,
    picture: usize,
) -> Option<t::LinkPreview> {
    let MessageContent::MessagePhoto(p) = pictures(SLOW)[picture].content.clone() else {
        return None;
    };
    Some(t::LinkPreview {
        url: url.into(),
        display_url: url.into(),
        site_name: "Example News".into(),
        title: title.into(),
        description: plain(text),
        author: String::new(),
        r#type: LinkPreviewType::Article(t::LinkPreviewTypeArticle {
            photo: Some(p.photo),
        }),
        has_large_media: true,
        show_large_media: true,
        show_media_above_description: false,
        skip_confirmation: true,
        show_above_text: false,
        instant_view_version: 0,
    })
}

pub(crate) fn tinted(me: i64, first: t::Message) -> Vec<t::Message> {
    let long = "https://www.example.com/news/2026/12/27/a-very-long-address-that-goes-on-and-on-and-on/with-many-words-in-it/and-a-number-1234567890/index.html?source=share";
    let title = "A headline that is long enough to need more than one line below the picture";
    let text = "And a description which says a few more things about the article, so that it surely takes several lines when it is as wide as the picture and not as wide as the address.";
    let mut l = vec![first];
    let mut add = |own: bool,
                   who: i64,
                   text: t::FormattedText,
                   card: Option<t::LinkPreview>,
                   to: Option<i64>| {
        let n = l.len() as i64 + 1;
        let mut m = made_up::message(SLOW, n * 1048576, "");
        m.date = ago(1798300000) + n as i32 * 400;
        m.is_outgoing = own;
        m.sender_id = by(if own { me } else { who });
        let mut text = text;
        if let Some(at) = text.text.find("https://") {
            text.entities.push(t::TextEntity {
                offset: at as i32,
                length: (text.text.len() - at) as i32,
                r#type: TextEntityType::Url,
            });
        }
        m.content = MessageContent::MessageText(t::MessageText {
            text,
            link_preview: card,
            link_preview_options: None,
        });
        m.reply_to = to.map(|id| {
            MessageReplyTo::Message(t::MessageReplyToMessage {
                chat_id: SLOW,
                message_id: id * 1048576,
                ..Default::default()
            })
        });
        l.push(m);
    };
    add(
        false,
        2003,
        plain("three shades and a reply"),
        None,
        Some(1),
    );
    add(true, me, plain("my reply to them"), None, Some(2));
    add(false, 2002, plain("a reply to me"), None, Some(3));
    let said = "Somebody said this, and it is a quote";
    add(
        false,
        2003,
        t::FormattedText {
            text: said.into(),
            entities: vec![t::TextEntity {
                offset: 0,
                length: said.len() as i32,
                r#type: TextEntityType::BlockQuote,
            }],
        },
        None,
        None,
    );
    add(true, me, plain(long), preview(long, title, text, 1), None);
    add(
        false,
        2003,
        plain("short https://example.com"),
        preview("https://example.com", title, text, 1),
        None,
    );
    add(
        false,
        2004,
        plain("https://example.com"),
        preview("https://example.com", title, text, 2),
        Some(6),
    );
    l
}

pub(crate) fn mini(name: &str) -> Option<t::Minithumbnail> {
    let data = std::fs::read(asset(&format!("{name}_i.jpg"))).ok()?;
    let set = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(set[(n >> (18 - 6 * i) & 63) as usize] as char)
            } else {
                out.push('=')
            }
        }
    }
    Some(t::Minithumbnail {
        width: 40,
        height: 40,
        data: out,
    })
}

pub(crate) fn pictures(user: i64) -> Vec<t::Message> {
    [("tall", 3000, 4000, true), ("wide", 4000, 1500, true), ("square", 900, 900, true), ("tall", 0, 0, true), ("tall", 0, 0, false), ("wide", 0, 0, false), ("narrow", 660, 4000, true), ("narrow", 660, 4000, true)].iter().enumerate().map(|(i, &(name, w, h, known))| { let mut m = made_up::message(user, (i as i64 + 1) * 1048576, ""); m.date = ago(1798300000) + i as i32 * 400; if i == 2 { m.is_outgoing = true; } if i == 4 || i == 5 { m.media_album_id = 77; }
    let file = |suffix: &str, id: i32| { let path = asset(&format!("{name}{suffix}.jpg")); let size = std::fs::metadata(&path).map_or(1, |m| m.len() as i64); let mut f = t::File::default(); f.id = 5000 + i as i32 * 10 + id; f.size = size; f.local.path = path; f.local.is_downloading_completed = true; f.local.downloaded_size = size; f };
    let shape = |max: f64| { let (a, b) = match name { "tall" => (3.0, 4.0), "narrow" => (0.66, 4.0), "wide" => (4.0, 1.5), _ => (1.0, 1.0) }; let k = max / f64::max(a, b); ((a * k) as i32, (b * k) as i32) };
    let mut sizes = vec![]; for (suffix, id, max) in [("_m", 1, 320.0), ("_x", 2, 800.0)] { let (w, h) = if known { shape(max) } else { (0, 0) }; sizes.push(t::PhotoSize { r#type: suffix[1..].into(), photo: file(suffix, id), width: w, height: h, progressive_sizes: vec![] }); } sizes.push(t::PhotoSize { r#type: "i".into(), photo: file("", 3), width: w, height: h, progressive_sizes: vec![] });
    m.content = MessageContent::MessagePhoto(t::MessagePhoto { photo: t::Photo { sizes, minithumbnail: mini(name), ..Default::default() }, caption: t::FormattedText { text: match i { 1 => "Підпис до широкого фото".into(), 2 => "Мій підпис над фото".into(), 6 => "Вузьке фото з підписом, який має вміститися в ширину фото разом із розмитими боками".into(), 4 => "Альбом із підписом зверху, досить довгим, щоб зайняти більше одного рядка в повідомленні".into(), _ => String::new() }, entities: vec![] }, video: None, show_caption_above_media: i == 1 || i == 2 || i == 4 || i == 5, has_spoiler: false, is_secret: false }); m }).collect()
}

pub(crate) const SHOP: i64 = 60006;

/// Checklists, a game, an invoice and paid pictures.
pub(crate) fn shop(me: i64) -> Vec<t::Message> {
    let photo = |i: usize| match &pictures(SHOP)[i].content {
        MessageContent::MessagePhoto(p) => p.photo.clone(),
        _ => unreachable!(),
    };
    let tasks: Vec<Value> = [("Buy tickets to Lviv", 2002, ago(1798300000)), ("Книга, яку обіцяли повернути ще минулого літа, і карта Карпат до неї", 0, 0), ("Pack the tent", 2003, ago(1798300000))].iter().enumerate().map(|(i, &(name, who, date))| { let who = if who == 0 { Value::Null } else { v(by(who)) }; json!({"@type":"checklistTask","id":(i + 1),"text":(plain(name)),"completed_by":who,"completion_date":date}) }).collect();
    let list = |title: &str, shared: bool, can: bool| {
        let (title, tasks) = (plain(title), tasks.clone());
        json!({"@type":"messageChecklist","list":{"@type":"checklist","title":title,"others_can_add_tasks":false,"can_add_tasks":false,"others_can_mark_tasks_as_done":shared,"can_mark_tasks_as_done":can,"tasks":tasks}})
    };
    let button = |text: &str, kind: &str| json!({"@type":"replyMarkupInlineKeyboard","force_reply":false,"rows":[[{"@type":"inlineKeyboardButton","text":text,"icon_custom_emoji_id":"0","style":{"@type":"buttonStyleDefault"},"type":{"@type":kind}}]]});
    let locked = |w: i32, h: i32, secs: i32, name: &str| json!({"@type":"paidMediaPreview","width":w,"height":h,"duration":secs,"minithumbnail":mini(name)});
    let bought = |i: usize| json!({"@type":"paidMediaPhoto","photo":photo(i),"video":null});
    let paid = |media: Vec<Value>, caption: &str| json!({"@type":"messagePaidMedia","star_count":50,"media":media,"caption":plain(caption),"show_caption_above_media":false});
    let bill = |receipt: i64, test: bool| json!({"@type":"messageInvoice","product_info":{"@type":"productInfo","title":"Tent for two","description":plain("Light and dry, 2.1 kg. Details: https://example.com"),"photo":photo(1)},"currency":"UAH","total_amount":349950,"start_parameter":"","is_test":test,"need_shipping_address":false,"receipt_message_id":receipt,"paid_media":null,"paid_media_caption":null});
    let game = json!({"@type":"messageGame","game":{"@type":"game","id":"1","short_name":"lumberjack","title":"Lumberjack","text":plain(""),"description":"Chop the tree and mind the branches!","photo":photo(0),"animation":null}});
    let all: Vec<(bool, Value, Value)> = vec![
        (false, list("Hike on Saturday", true, true), Value::Null),
        (true, list("My own list", false, true), Value::Null),
        (false, list("Only to look at", false, false), Value::Null),
        (
            false,
            json!({"@type":"messageChecklistTasksDone","checklist_message_id":1048576,"marked_as_done_task_ids":[1, 3],"marked_as_not_done_task_ids":[]}),
            Value::Null,
        ),
        (
            false,
            game,
            button("Play Lumberjack", "inlineKeyboardButtonTypeCallbackGame"),
        ),
        (
            false,
            json!({"@type":"messageGameScore","game_message_id":5 * 1048576,"game_id":"1","score":42}),
            Value::Null,
        ),
        (
            false,
            bill(0, true),
            button("Pay 3499.50 ₴", "inlineKeyboardButtonTypeBuy"),
        ),
        (
            true,
            json!({"@type":"messagePaymentSuccessful","invoice_chat_id":SHOP,"invoice_message_id":7 * 1048576,"currency":"UAH","total_amount":349950,"subscription_until_date":0,"is_recurring":false,"is_first_recurring":false,"invoice_name":"Tent for two"}),
            Value::Null,
        ),
        (
            false,
            paid(vec![locked(1280, 720, 0, "wide")], ""),
            Value::Null,
        ),
        (
            false,
            paid(
                vec![
                    locked(600, 800, 0, "tall"),
                    locked(800, 800, 15, "square"),
                    locked(800, 300, 0, "wide"),
                ],
                "Три знімки з походу",
            ),
            Value::Null,
        ),
        (
            false,
            paid(vec![bought(1)], "One that is bought"),
            Value::Null,
        ),
        (
            false,
            paid(vec![bought(0), bought(1), bought(2)], ""),
            Value::Null,
        ),
    ];
    all.into_iter()
        .enumerate()
        .map(|(i, (mine, content, markup))| {
            let mut m = made_up::message(SHOP, (i as i64 + 1) * 1048576, "");
            m.date = ago(1798300000) + i as i32 * 400;
            m.is_outgoing = mine;
            if mine {
                m.sender_id = by(me);
            }
            m.content = serde_json::from_value(content).unwrap();
            m.reply_markup = serde_json::from_value(markup).unwrap();
            m
        })
        .collect()
}

pub(crate) const STREAM: i64 = -950;

/// Photos that still have to be downloaded, among texts and videos.
pub(crate) const HIDDEN: i64 = 2666000;

pub(crate) fn saved(me: i64) -> Vec<t::Message> {
    let film = me * 10 + 2;
    [
        (me, "Buy a gas canister and a map before Friday", "❤", 1),
        (NEWS_CH, "Новий маршрут готовий #карпати #похід", "🔥", 1),
        (HIDDEN, "Somebody wrote this and hid the name", "", 0),
        (me, "Passwords live in the keyring, not here", "", 0),
        (film, "Повідомлення номер 7 про завтрашню поїздку", "❤", 1),
        (GROUP, "Meet at the station at 7:40, platform 3", "👍", 1),
        (
            me,
            "Ideas for the winter trip: huts, trains, snowshoes",
            "❤",
            1,
        ),
        (NEWS_CH, "Whole album is up: #карпати", "", 0),
        (me, "Call the landlord", "🔥", 1),
    ]
    .iter()
    .enumerate()
    .map(|(n, &(topic, words, tag, _))| {
        let mut m = made_up::message(me, (n as i64 + 1) * 1048576, words);
        m.date = ago(1798200000) + n as i32 * 9000;
        m.is_outgoing = topic == me;
        m.sender_id = by(me);
        m.topic_id = Some(MessageTopic::SavedMessages(t::MessageTopicSavedMessages {
            saved_messages_topic_id: topic,
        }));
        if !tag.is_empty() {
            m.interaction_info = tagged(&[tag]);
        }
        m
    })
    .collect()
}

pub(crate) fn tagged(l: &[&str]) -> Option<t::MessageInteractionInfo> {
    let l: Vec<(&str, i32, bool, &[i64])> = l.iter().map(|e| (*e, 1, true, &[][..])).collect();
    let mut i = reacted(&l);
    if let Some(r) = i.as_mut().and_then(|i| i.reactions.as_mut()) {
        r.are_tags = true;
        r.can_get_added_reactions = false;
    }
    i
}

pub(crate) fn stream() -> Vec<t::Message> {
    (1..=600)
        .map(|n: i64| {
            let mut m = made_up::message(
                STREAM,
                n * 1048576,
                &format!("Повідомлення {n} між фотографіями з поїздки, щоб було що читати"),
            );
            m.date = ago(1798300000) + n as i32 * 60;
            m.sender_id = by(2001 + n % 6);
            if n % 5 == 0 {
                return m;
            }
            let name = ["tall", "wide", "square"][n as usize % 3];
            let (w, h) = [(600, 800), (800, 300), (800, 800)][n as usize % 3];
            let f = remote(&format!("{name}_x.jpg"));
            m.content = MessageContent::MessagePhoto(t::MessagePhoto {
                photo: t::Photo {
                    sizes: vec![t::PhotoSize {
                        r#type: "x".into(),
                        photo: f,
                        width: w,
                        height: h,
                        progressive_sizes: vec![],
                    }],
                    minithumbnail: mini(name),
                    ..Default::default()
                },
                caption: plain(if n % 4 == 0 {
                    "Підпис до фото"
                } else {
                    ""
                }),
                video: None,
                show_caption_above_media: false,
                has_spoiler: false,
                is_secret: false,
            });
            m
        })
        .collect()
}

pub(crate) fn peak_posts() -> Vec<t::Message> {
    let mut l: Vec<_> = pictures(PEAKS).into_iter().take(3).collect();
    for (i, words) in [
        "The Hoverla trail is open again after the storm",
        "Snow line today: 1450 m",
        "Which hut has the best tea? Tell us in the comments",
        "New map of the ridge, for printing",
        "Weekend forecast: clear, −8 °C, light wind",
    ]
    .iter()
    .enumerate()
    {
        l.push(made_up::message(PEAKS, (i as i64 + 4) * 1048576, words));
    }
    for (i, m) in l.iter_mut().enumerate() {
        m.date = ago(1797800000) + i as i32 * 70000;
        m.is_outgoing = false;
        m.is_channel_post = true;
        m.media_album_id = 0;
        m.sender_id = MessageSender::Chat(t::MessageSenderChat { chat_id: PEAKS });
        m.interaction_info = reacted(&[("❤", 40, false, &[])]);
        if let Some(x) = &mut m.interaction_info {
            x.view_count = [31200, 31417, 7, 128, 30, 5400, 30, 12][i % 8];
            x.forward_count = 160;
        }
        if i >= 4 {
            m.is_outgoing = true;
            m.interaction_info.as_mut().unwrap().reactions = None;
        }
        if i == 5 {
            m.edit_date = m.date + 60;
        }
    }
    l
}

pub(crate) fn still(i: i32) -> MessageContent {
    let mut v = picture_sticker(900, 1);
    v["sticker"] = filed(asset(&format!("sticker{}.webp", i % 4)), 99000 + i);
    MessageContent::MessageSticker(t::MessageSticker {
        sticker: serde_json::from_value(v).unwrap(),
        is_premium: false,
    })
}
