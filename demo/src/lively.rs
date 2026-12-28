//! The busy chats: long histories with a bit of everything, the same at every start. Only the
//! end of each is on the computer, the rest comes from "Telegram" while scrolling up.

use crate::made_up;
use crate::markup::{length, mark};
use crate::*;

const HIKE: i64 = -1000000001501;
const CITY: i64 = -1000000001502;
const CAFE: i64 = -1000000001503;
const MUSIC: i64 = -1000000001504;
const SOFIA: i64 = 2000;
pub(crate) const PINNED_CHATS: [i64; 2] = [HIKE, SOFIA];
const DANYLO: i64 = 2001;

const FIRST_PAGE: usize = 24;
const STEP: i64 = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Private,
    Group,
    Channel,
}

struct Lively {
    id: i64,
    title: &'static str,
    about: &'static str,
    kind: Kind,
    face: u8,
    count: usize,
    members: i32,
    unread: usize,
    words: &'static [&'static str],
}

const CHATS: [Lively; 6] = [
    Lively {
        id: HIKE,
        title: "Похід у Карпати 🏔",
        about: "Збираємось щосуботи о сьомій. Маршрути, фото і суперечки про каву.",
        kind: Kind::Group,
        face: 2,
        count: 1500,
        members: 8,
        unread: 9,
        words: &UKRAINIAN,
    },
    Lively {
        id: SOFIA,
        title: "Sofia Melnyk",
        about: "",
        kind: Kind::Private,
        face: 0,
        count: 900,
        members: 0,
        unread: 0,
        words: &UKRAINIAN,
    },
    Lively {
        id: CITY,
        title: "Місто над річкою",
        about: "Новини вигаданого міста. Жодна не справжня.",
        kind: Kind::Channel,
        face: 5,
        count: 600,
        members: 48213,
        unread: 3,
        words: &UKRAINIAN,
    },
    Lively {
        id: CAFE,
        title: "Late Night Code",
        about: "Small programs, big opinions.",
        kind: Kind::Group,
        face: 3,
        count: 1200,
        members: 8,
        unread: 0,
        words: &ENGLISH,
    },
    Lively {
        id: MUSIC,
        title: "Музика без слів 🎧",
        about: "Одна пісня на день, інколи десять.",
        kind: Kind::Group,
        face: 7,
        count: 500,
        members: 8,
        unread: 0,
        words: &UKRAINIAN,
    },
    Lively {
        id: DANYLO,
        title: "Danylo Kravets",
        about: "",
        kind: Kind::Private,
        face: 1,
        count: 400,
        members: 0,
        unread: 2,
        words: &ENGLISH,
    },
];

const UKRAINIAN: [&str; 44] = [
    "Доброго ранку!",
    "Хто бере намет?",
    "Я вже виходжу, буду за десять хвилин",
    "Ого, оце краєвид 😍",
    "Ні",
    "А можна трохи пізніше?",
    "Поїзд о 07:42, шостий вагон",
    "Я знову забув ліхтарик",
    "Домовились 👌",
    "Там зараз туман, нічого не видно, але дуже гарно",
    "хаха",
    "Скинь, будь ласка, фото з суботи",
    "Не чую телефон, пишіть сюди",
    "Кава закінчилась. Це не навчальна тривога.",
    "Хтось бачив мої рукавиці? Сірі, одна з діркою",
    "Дякую!!",
    "Завтра обіцяють сонце",
    "а потім знову дощ",
    "Я за",
    "Можемо піти довшою стежкою, вона легша і там є джерело",
    "Зустрічаємось біля старого мосту",
    "Це точно було вчора?",
    "🔥🔥🔥",
    "Собака теж іде",
    "Пів години стоїмо, бо Петро фотографує гриб",
    "Гриб гарний, між іншим",
    "ок",
    "Напишу, коли доїду",
    "Доїхали 🎉",
    "Хто готує вечерю, той не миє посуд, це закон",
    "Я подивлюсь увечері й відповім нормально, зараз трохи біжу",
    "Мені подобається другий варіант",
    "Перший кращий",
    "Візьміть теплі шкарпетки, зверху мінус два",
    "Сьогодні пройшли 18 кілометрів, ноги передають вітання",
    "А хто це на третьому фото?",
    "Не питай 😅",
    "Гаразд, тоді в неділю",
    "Можу взяти ще двох у машину",
    "Я принесу пиріг",
    "З чим пиріг?",
    "З вишнями",
    "Тоді я точно йду",
    "Скільки це коштує?",
];

const ENGLISH: [&str; 40] = [
    "Good morning!",
    "It compiles, ship it",
    "wait, no",
    "Who broke the build?",
    "It was me. I'm sorry. I'm fixing it.",
    "Works on my machine 🤷",
    "Can you send me that link again?",
    "lol",
    "I rewrote it twice and ended up with the first version",
    "That is a feature",
    "Tests are green 🎉",
    "Give me five minutes",
    "It has been two hours",
    "Has anybody tried turning it off and on again?",
    "I'll look at it tomorrow with fresh eyes",
    "Nice!",
    "The bug was a missing minus sign. Three days.",
    "Coffee?",
    "Always",
    "I don't think anybody reads the manual",
    "I wrote the manual",
    "sorry",
    "This is the good kind of weird",
    "Agreed, let's keep it simple",
    "What does this button do?",
    "👀",
    "Please don't deploy on a Friday",
    "It's Thursday somewhere",
    "Same thing happened to me last week, restarting the router helped, no idea why",
    "I have a theory",
    "The theory was wrong",
    "ok but why",
    "Naming things is hard, so it's called thing2 for now",
    "Thanks, that was it!",
    "See you at eight",
    "Running late, start without me",
    "My cat walked over the keyboard and improved the code",
    "Let's vote",
    "Done ✅",
    "I'll bring snacks",
];

const MARKED: [&str; 12] = [
    "**План на суботу**\n\n1. __07:42__ потяг, шостий вагон\n2. __10:15__ старт від мосту\n3. ~~Обід у колибі~~ колиба зачинена, беремо своє\n\nПитання до @sofia_melnyk, теги #похід #карпати",
    "Памʼятка: `зарядити ліхтарик`, `взяти воду`, **не забути каву**",
    "> Гори не питають, чи ти готовий.\n> Вони просто стоять.\n\n__Напис на колибі, автор невідомий__",
    "Спойлер до фільму: ||вони всі дійшли до вершини, а **собака** була першою||",
    "```rust\nfn main() {\n    let peaks = [\"Hoverla\", \"Petros\", \"Syvulia\"];\n    for (height, peak) in peaks.iter().enumerate() {\n        println!(\"{height}: {peak}\");\n    }\n}\n```\nThis one finally works",
    "```python\ndef coffee(cups):\n    return \"awake\" if cups > 2 else coffee(cups + 1)\n```",
    "**bold**, __italic__, ++underlined++, ~~gone~~, `code`, ||hidden|| and [a link](https://example.com/hello), all in one line",
    "**Everything __can be__ mixed**, even ~~a **lot** of it~~, and #tags work too",
    "Run this first:\n```bash\ncargo build --release\n./target/release/thing2 --verbose\n```\nand then tell me what it says",
    "Документація тут: https://example.com/docs/start, питання пишіть @danylo або командою /help",
    "> I would rather have questions that can't be answered than answers that can't be questioned.\n\nstill thinking about this one",
    "**Чеклист**\n— намет ✅\n— газ ✅\n— [карта маршруту](https://example.com/map) ✅\n— здоровий глузд ❓",
];

const LONG: [&str; 4] = [
    "Коротко про суботу, бо всі питають. Вийшли пізніше, ніж хотіли, бо чекали на Юрія, а Юрій чекав на нас з іншого боку вокзалу. Перші дві години йшли лісом, потім відкрилося плато, і там ми просто сіли й мовчали хвилин двадцять. Вітер був такий, що чай холонув швидше, ніж ми його наливали.\n\nНазад спускалися іншою стежкою. Вона довша, зате там є джерело і старий сад, де ще лишилися яблука. Наступного разу беремо більше кави й менше речей.",
    "A longer one, sorry. I spent the evening moving everything to the new layout, and it turned out that half of the old code was only there to work around the other half. So I deleted both. It is now 400 lines shorter, starts faster, and does exactly the same thing, except for the one button that nobody could explain anyway.\n\nIf you miss that button, please tell me what it did.",
    "Міська рада вигаданого міста вирішила, що новий міст назвуть на честь кота, який десять років зустрічав пасажирів на старій пристані. За пропозицію проголосували одноголосно, кіт утримався.\n\nРух мостом відкриють навесні. До того часу човни ходитимуть щопівгодини, а для велосипедів додадуть окремий причал.",
    "> Перше правило походу: ніхто не йде сам. Друге правило: якщо хтось каже, що до вершини лишилося пʼятнадцять хвилин, це неправда. Третє правило: сухі шкарпетки важливіші за гарні фото. Четверте правило: сміття несемо вниз, навіть якщо воно не наше. Пʼяте правило: останній шматок пирога належить тому, хто його ніс.\n\nПереписала з дверей притулку, щоб не загубити",
];

const POLLS: [(&str, &[&str], Option<i32>); 5] = [
    (
        "Куди йдемо в суботу?",
        &["На хребет", "До водоспаду", "Просто в ліс", "Я сплю"],
        None,
    ),
    (
        "Tabs or spaces?",
        &["Tabs", "Spaces", "Whatever the formatter says"],
        None,
    ),
    (
        "Котра гора найвища в Україні?",
        &["Петрос", "Говерла", "Сивуля"],
        Some(1),
    ),
    (
        "Кава чи чай?",
        &["Кава", "Чай", "Вода з джерела", "Усе разом"],
        None,
    ),
    (
        "What prints 0.1 + 0.2?",
        &["0.3", "0.30000000000000004", "Regret"],
        Some(1),
    ),
];

const PHOTO_SIZES: [(i32, i32); 16] = [
    (1280, 853),
    (1280, 720),
    (853, 1280),
    (1080, 1080),
    (1280, 853),
    (720, 1280),
    (1280, 640),
    (1280, 960),
    (1280, 800),
    (853, 1280),
    (1080, 1080),
    (1280, 720),
    (1280, 960),
    (1280, 720),
    (853, 1280),
    (1280, 853),
];
/// Name, width, height and seconds.
const VIDEOS: [(&str, i32, i32, i32); 4] = [
    ("wide", 960, 540, 40),
    ("upright", 540, 960, 12),
    ("ball", 640, 640, 8),
    ("dusk", 960, 540, 14),
];
/// Performer, title and seconds.
const SONGS: [(&str, &str, i32); 3] = [
    ("Сусід знизу", "Трамвай о п’ятій", 32),
    ("Paper Lanterns", "Slow Morning", 26),
    ("Верховина 8-bit", "Стежка вгору", 30),
];

/// The oldest message of each busy chat that has arrived.
static ARRIVED: Mutex<Option<HashMap<i64, i64>>> = Mutex::new(None);

/// Repeatable chance (xorshift).
struct Chance(u64);

impl Chance {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % limit.max(1)
    }

    fn of<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }

    fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }
}

pub(crate) fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | u32::from(chunk.get(at).copied().unwrap_or_default())
        });
        for at in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * at) & 63) as usize];
            out.push(if at <= chunk.len() {
                letter as char
            } else {
                '='
            });
        }
    }
    out
}

fn thumbnail(name: &str, width: i32, height: i32) -> Option<t::Thumbnail> {
    Some(t::Thumbnail {
        format: ThumbnailFormat::Jpeg,
        width,
        height,
        file: remote(name),
    })
}

fn photo(number: usize) -> t::Photo {
    let (width, height) = PHOTO_SIZES[number % PHOTO_SIZES.len()];
    let name = format!("photo{}", number % PHOTO_SIZES.len());
    t::Photo {
        minithumbnail: mini(&name),
        sizes: vec![t::PhotoSize {
            r#type: "x".into(),
            photo: remote(&format!("{name}.jpg")),
            width,
            height,
            progressive_sizes: vec![],
        }],
        ..Default::default()
    }
}

fn photo_message(number: usize, caption: t::FormattedText, has_spoiler: bool) -> MessageContent {
    MessageContent::MessagePhoto(t::MessagePhoto {
        photo: photo(number),
        video: None,
        caption,
        show_caption_above_media: false,
        has_spoiler,
        is_secret: false,
    })
}

fn video_message(number: usize, caption: t::FormattedText) -> MessageContent {
    let (name, width, height, duration) = VIDEOS[number % VIDEOS.len()];
    MessageContent::MessageVideo(t::MessageVideo {
        video: t::Video {
            duration,
            width,
            height,
            file_name: format!("{name}.mp4"),
            mime_type: "video/mp4".into(),
            has_stickers: false,
            supports_streaming: true,
            minithumbnail: mini(&format!("{name}_v")),
            thumbnail: thumbnail(&format!("{name}_v.jpg"), width / 2, height / 2),
            video: remote(&format!("{name}.mp4")),
        },
        alternative_videos: vec![],
        storyboards: vec![],
        cover: None,
        start_timestamp: 0,
        caption,
        show_caption_above_media: false,
        has_spoiler: false,
        is_secret: false,
    })
}

fn gif_message(number: usize) -> MessageContent {
    let (name, width, height, duration) = VIDEOS[1 + number % 3];
    MessageContent::MessageAnimation(t::MessageAnimation {
        animation: t::Animation {
            duration,
            width,
            height,
            file_name: format!("{name}.mp4"),
            mime_type: "video/mp4".into(),
            has_stickers: false,
            minithumbnail: mini(&format!("{name}_v")),
            thumbnail: thumbnail(&format!("{name}_v.jpg"), width / 2, height / 2),
            animation: remote(&format!("{name}.mp4")),
        },
        caption: plain(""),
        show_caption_above_media: false,
        has_spoiler: false,
        is_secret: false,
    })
}

fn song_message(number: usize) -> MessageContent {
    let (performer, title, duration) = SONGS[number % SONGS.len()];
    let cover = format!("cover{}", number % SONGS.len());
    MessageContent::MessageAudio(t::MessageAudio {
        audio: t::Audio {
            duration,
            title: title.into(),
            performer: performer.into(),
            file_name: format!("{performer} - {title}.mp3"),
            mime_type: "audio/mpeg".into(),
            album_cover_minithumbnail: mini(&cover),
            album_cover_thumbnail: thumbnail(&format!("{cover}.jpg"), 400, 400),
            external_album_covers: vec![],
            audio: remote(&format!("song{}.mp3", number % SONGS.len())),
        },
        caption: plain(""),
    })
}

fn voice_message(chance: &mut Chance) -> MessageContent {
    let number = chance.below(2);
    let waveform: Vec<u8> = (0..63).map(|_| chance.below(256) as u8).collect();
    MessageContent::MessageVoiceNote(t::MessageVoiceNote {
        voice_note: t::VoiceNote {
            duration: [7, 19][number],
            waveform: base64(&waveform),
            mime_type: "audio/ogg".into(),
            speech_recognition_result: None,
            voice: remote(&format!("voice{number}.ogg")),
        },
        caption: plain(""),
        is_listened: chance.percent(70),
    })
}

fn round_message() -> MessageContent {
    MessageContent::MessageVideoNote(t::MessageVideoNote {
        video_note: t::VideoNote {
            duration: 40,
            waveform: String::new(),
            length: 384,
            minithumbnail: mini("round_v"),
            thumbnail: thumbnail("round_v.jpg", 384, 384),
            speech_recognition_result: None,
            video: remote("round.mp4"),
        },
        is_viewed: true,
        is_secret: false,
    })
}

fn document_message(chance: &mut Chance) -> MessageContent {
    let (file, name, mime) = *chance.of(&[
        ("list.txt", "Список речей.txt", "text/plain"),
        ("budget.csv", "budget.csv", "text/csv"),
        ("pattern1.svg", "Візерунок.svg", "image/svg+xml"),
    ]);
    MessageContent::MessageDocument(t::MessageDocument {
        document: t::Document {
            file_name: name.into(),
            mime_type: mime.into(),
            minithumbnail: None,
            thumbnail: None,
            document: remote(file),
        },
        caption: plain(""),
    })
}

fn poll_message(id: i64, chance: &mut Chance, is_channel: bool) -> MessageContent {
    let (question, options, right) = *chance.of(&POLLS);
    let scale = if is_channel { 900 } else { 4 };
    let counts: Vec<i32> = options.iter().map(|_| chance.below(scale) as i32).collect();
    let mut poll = t::Poll {
        id,
        question: plain(question),
        options: options
            .iter()
            .zip(counts)
            .enumerate()
            .map(|(at, (option, voter_count))| t::PollOption {
                id: at.to_string(),
                text: plain(option),
                media: None,
                voter_count,
                vote_percentage: 0,
                recent_voter_ids: vec![],
                is_chosen: false,
                is_being_chosen: false,
                author: None,
                addition_date: 0,
            })
            .collect(),
        total_voter_count: 0,
        recent_voter_ids: vec![],
        can_get_voters: false,
        can_see_results: true,
        is_anonymous: true,
        allows_multiple_answers: right.is_none() && options.len() > 3,
        allows_revoting: right.is_none(),
        members_only: false,
        country_codes: vec![],
        option_order: vec![],
        r#type: match right {
            Some(right) => PollType::Quiz(t::PollTypeQuiz {
                correct_option_ids: vec![right],
                explanation: plain("Тепер ви знаєте 🙂"),
                explanation_media: None,
            }),
            None => PollType::Regular,
        },
        open_period: 0,
        close_date: 0,
        is_closed: false,
        vote_restriction_reason: None,
    };
    count_votes(&mut poll);
    MessageContent::MessagePoll(t::MessagePoll {
        poll,
        description: plain(""),
        media: None,
        can_add_option: false,
    })
}

pub(crate) fn count_votes(poll: &mut t::Poll) {
    let total: i32 = poll.options.iter().map(|option| option.voter_count).sum();
    poll.total_voter_count = total;
    for option in &mut poll.options {
        option.vote_percentage = option.voter_count * 100 / total.max(1);
    }
}

fn text_message(text: t::FormattedText, link_preview: Option<t::LinkPreview>) -> MessageContent {
    MessageContent::MessageText(t::MessageText {
        text,
        link_preview,
        link_preview_options: None,
    })
}

fn link_message(number: usize) -> MessageContent {
    let (text, site, title, about) = [
        (
            "Почитайте, це про нашу стежку: https://example.com/trail",
            "Гірський щоденник",
            "Стежка, якої немає на карті",
            "Чому найкращі маршрути знаходять випадково і що взяти з собою, коли телефон не ловить.",
        ),
        (
            "https://example.com/slow-code",
            "Late Night Code",
            "In praise of slow programs",
            "Not every program has to be fast. Some have to be finished.",
        ),
        (
            "Афіша на вихідні https://example.com/weekend",
            "Місто над річкою",
            "Кіно на пристані, джаз на даху",
            "Що робити у вигаданому місті, коли справжнє набридло.",
        ),
    ][number % 3];
    let url = text.split_whitespace().last().unwrap_or_default();
    let preview = t::LinkPreview {
        url: url.into(),
        display_url: url.trim_start_matches("https://").into(),
        site_name: site.into(),
        title: title.into(),
        description: plain(about),
        author: String::new(),
        r#type: LinkPreviewType::Article(t::LinkPreviewTypeArticle {
            photo: Some(photo(number)),
        }),
        has_large_media: true,
        show_large_media: number.is_multiple_of(2),
        show_media_above_description: false,
        skip_confirmation: false,
        show_above_text: false,
        instant_view_version: 0,
    };
    text_message(mark(text), Some(preview))
}

fn sticker_message(number: usize) -> MessageContent {
    still(number as i32)
}

fn contact_message(id: i64) -> MessageContent {
    let user = person(id);
    MessageContent::MessageContact(t::MessageContact {
        contact: t::Contact {
            phone_number: "380000000000".into(),
            first_name: user.first_name,
            last_name: user.last_name,
            vcard: String::new(),
            user_id: id,
        },
    })
}

fn reactions(chance: &mut Chance, chat: &Lively, me: i64) -> Option<t::MessageReactions> {
    const EMOJI: [&str; 9] = ["👍", "❤", "🔥", "😁", "🎉", "👏", "😱", "🤔", "🙏"];
    let is_channel = chat.kind == Kind::Channel;
    if !chance.percent(if is_channel { 95 } else { 22 }) {
        return None;
    }
    let first = chance.below(EMOJI.len());
    let kinds = 1 + chance.below(if is_channel { 5 } else { 3 });
    let reactions = (0..kinds)
        .map(|at| {
            let limit = if is_channel { 700 / (at + 1) } else { 4 };
            let total_count = 1 + chance.below(limit) as i32;
            let who = (0..total_count.min(3)).map(|n| by(2002 + (n as i64 + at as i64) % 6));
            let is_chosen = !is_channel && chance.percent(25);
            let mut recent_sender_ids: Vec<_> = who.collect();
            if is_chosen && let Some(first) = recent_sender_ids.first_mut() {
                *first = by(me);
            }
            t::MessageReaction {
                r#type: ReactionType::Emoji(t::ReactionTypeEmoji {
                    emoji: EMOJI[(first + at) % EMOJI.len()].into(),
                }),
                total_count,
                is_chosen,
                used_sender_id: None,
                recent_sender_ids: if is_channel {
                    vec![]
                } else {
                    recent_sender_ids
                },
            }
        })
        .collect();
    Some(t::MessageReactions {
        reactions,
        are_tags: false,
        paid_reactors: vec![],
        can_get_added_reactions: !is_channel,
    })
}

/// A few words out of the middle of a text.
fn quote_of(text: &t::FormattedText, chance: &mut Chance) -> Option<t::TextQuote> {
    let words: Vec<&str> = text.text.split(' ').collect();
    if words.len() < 4 || text.text.contains('\n') {
        return None;
    }
    let from = chance.below(words.len() - 2);
    let count = 2 + chance.below((words.len() - from - 1).min(7));
    let before: String = words[..from]
        .iter()
        .map(|word| format!("{word} "))
        .collect();
    let quote = words[from..(from + count).min(words.len())].join(" ");
    Some(t::TextQuote {
        text: plain(&quote),
        rich_texts: vec![],
        position: length(&before),
        is_manual: true,
    })
}

fn reply(
    chat: i64,
    written: &[t::Message],
    chance: &mut Chance,
    with_quote: bool,
) -> Option<MessageReplyTo> {
    let reach = if chance.percent(15) { 300 } else { 12 };
    let near = 1 + chance.below(reach);
    let original = written.get(written.len().checked_sub(near)?)?;
    let quote = match &original.content {
        MessageContent::MessageText(content) if with_quote => quote_of(&content.text, chance),
        _ => None,
    };
    Some(MessageReplyTo::Message(t::MessageReplyToMessage {
        chat_id: chat,
        message_id: original.id,
        quote,
        ..Default::default()
    }))
}

/// One message or album, by a roll of the dice. The last ones are chosen, so that a chat opens
/// with something to see.
fn next_content(chat: &Lively, id: i64, dice: usize, chance: &mut Chance) -> Vec<MessageContent> {
    let number = chance.below(1000);
    let words = |chance: &mut Chance| plain(chance.of(chat.words));
    let one = match dice {
        0..32 => text_message(words(chance), None),
        32..42 => text_message(mark(chance.of(&MARKED)), None),
        42..46 => text_message(mark(chance.of(&LONG)), None),
        46..50 => text_message(
            plain(chance.of(&["🔥", "😂😂", "❤️", "👍", "🥳🎉", "🐈"])),
            None,
        ),
        50..60 => {
            let caption = if chance.percent(50) {
                words(chance)
            } else {
                plain("")
            };
            photo_message(number, caption, chance.percent(6))
        }
        60..69 => {
            let count = 2 + chance.below(8);
            return (0..count)
                .map(|at| {
                    let caption = if at == 0 && number % 3 > 0 {
                        words(chance)
                    } else {
                        plain("")
                    };
                    if chance.percent(25) {
                        video_message(number + at, caption)
                    } else {
                        photo_message(number + at, caption, false)
                    }
                })
                .collect();
        }
        69..74 => {
            let caption = if chance.percent(50) {
                words(chance)
            } else {
                plain("")
            };
            video_message(number, caption)
        }
        74..77 => gif_message(number),
        77..81 => sticker_message(number),
        81..85 => voice_message(chance),
        85..86 => round_message(),
        86..90 => song_message(number),
        90..91 => {
            return (0..3).map(|at| song_message(number + at)).collect();
        }
        91..93 => document_message(chance),
        93..95 => poll_message(id, chance, chat.kind == Kind::Channel),
        95..98 => link_message(number),
        98 => contact_message(2002 + number as i64 % 6),
        _ => text_message(mark(chance.of(&MARKED)), None),
    };
    vec![one]
}

/// What may stand in a chat of this kind, or what the end of a chat shows.
fn roll(chat: &Lively, left: usize, chance: &mut Chance) -> usize {
    const LAST: [usize; 14] = [62, 0, 33, 93, 81, 1, 50, 36, 86, 95, 2, 77, 63, 0];
    if left < LAST.len() * 2 {
        return if left.is_multiple_of(2) {
            LAST[LAST.len() - 1 - left / 2]
        } else {
            chance.below(60)
        };
    }
    match chat.id {
        MUSIC if chance.percent(45) => 86 + chance.below(5),
        CAFE if chance.percent(20) => 32 + chance.below(10),
        CITY => *chance.of(&[33, 42, 44, 51, 52, 62, 63, 64, 70, 71, 93, 94, 95, 96]),
        _ => chance.below(100),
    }
}

fn service(chat: &Lively, written: &[t::Message], chance: &mut Chance) -> Option<MessageContent> {
    if chat.kind != Kind::Group || !chance.percent(1) {
        return None;
    }
    Some(match chance.below(3) {
        0 => MessageContent::MessageChatAddMembers(t::MessageChatAddMembers {
            member_user_ids: vec![2002 + chance.below(6) as i64],
        }),
        1 => MessageContent::MessageChatChangeTitle(t::MessageChatChangeTitle {
            title: chat.title.into(),
        }),
        _ => MessageContent::MessagePinMessage(t::MessagePinMessage {
            message_id: written.last()?.id,
        }),
    })
}

fn history(chat: &Lively, me: i64) -> Vec<t::Message> {
    let mut chance = Chance(chat.id.unsigned_abs() * 7919 + 31);
    let mut written: Vec<t::Message> = Vec::with_capacity(chat.count + 10);
    let mut date = 0;
    let mut sender = me;
    while written.len() < chat.count {
        date += match chance.below(10) {
            0..7 => 15 + chance.below(240),
            7..9 => 600 + chance.below(7000),
            _ => 20_000 + chance.below(40_000),
        } as i32;
        if chance.percent(60) {
            sender = match chat.kind {
                Kind::Private if sender == me => chat.id,
                Kind::Private => me,
                Kind::Group if chance.percent(22) => me,
                _ => 2000 + chance.below(8) as i64,
            };
        }
        let first = written.len() as i64 + 1;
        let is_service = service(chat, &written, &mut chance);
        let is_message = is_service.is_none();
        let left = chat.count - written.len();
        let dice = roll(chat, left, &mut chance);
        let contents = match is_service {
            Some(content) => vec![content],
            None => next_content(chat, first * STEP, dice, &mut chance),
        };
        let reply_to = if is_message && chat.kind != Kind::Channel && chance.percent(24) {
            let with_quote = chance.percent(45);
            reply(chat.id, &written, &mut chance, with_quote)
        } else {
            None
        };
        let forward_info = (is_message && chance.percent(4)).then(|| t::MessageForwardInfo {
            origin: if chance.percent(50) {
                MessageOrigin::User(t::MessageOriginUser {
                    sender_user_id: 2000 + chance.below(8) as i64,
                })
            } else {
                MessageOrigin::Channel(t::MessageOriginChannel {
                    chat_id: CITY,
                    message_id: 40 * STEP,
                    author_signature: String::new(),
                })
            },
            date: date - 5000,
            source: None,
            public_service_announcement_type: String::new(),
        });
        let reactions = if is_message {
            reactions(&mut chance, chat, me)
        } else {
            None
        };
        let is_album = contents.len() > 1;
        for (at, content) in contents.into_iter().enumerate() {
            let id = first + at as i64;
            let mut message = made_up::message(chat.id, id * STEP, "");
            message.content = content;
            message.date = date;
            message.media_album_id = if is_album { first } else { 0 };
            message.forward_info = forward_info.clone();
            if at == 0 {
                message.reply_to = reply_to.clone();
            }
            if chat.kind == Kind::Channel {
                message.is_channel_post = true;
                message.sender_id = MessageSender::Chat(t::MessageSenderChat { chat_id: chat.id });
            } else {
                message.is_outgoing = sender == me;
                message.sender_id = by(sender);
            }
            if chance.percent(3) && is_message && !is_album {
                message.edit_date = date + 60;
            }
            let reactions = if at == 0 { reactions.clone() } else { None };
            if chat.kind == Kind::Channel || reactions.is_some() {
                message.interaction_info = Some(t::MessageInteractionInfo {
                    view_count: if chat.kind == Kind::Channel {
                        4000 + (chat.count - written.len().min(chat.count)) as i32 * 31
                    } else {
                        0
                    },
                    forward_count: 0,
                    reply_info: None,
                    reactions,
                });
            }
            written.push(message);
        }
    }
    let shift = now() - 90 - date - chat.id.unsigned_abs() as i32 % 7 * 400;
    for message in &mut written {
        message.date += shift;
        if message.edit_date > 0 {
            message.edit_date += shift;
        }
        if let Some(forward) = &mut message.forward_info {
            forward.date += shift;
        }
    }
    written
}

pub(crate) fn is_lively(chat: i64) -> bool {
    CHATS.iter().any(|it| it.id == chat)
}

pub(crate) fn about(supergroup: i64) -> Option<(&'static str, i32)> {
    let chat = CHATS.iter().find(|it| supergroup_id(it.id) == supergroup)?;
    Some((chat.about, chat.members))
}

pub(crate) fn supergroup_id(chat: i64) -> i64 {
    -chat - 1_000_000_000_000
}

/// The first photo of a chat or person, which is on the computer already.
pub(crate) fn face(number: i64) -> Option<t::ChatPhotoInfo> {
    let file = local(asset(&format!("face{}.jpg", number.rem_euclid(8))));
    Some(t::ChatPhotoInfo {
        small: file.clone(),
        big: file,
        minithumbnail: None,
        has_animation: false,
        is_personal: false,
    })
}

pub(crate) fn fill(account: &mut Client) {
    let me = account.me().id;
    for chat in &CHATS {
        let mut messages = history(chat, me);
        pin_some(&mut messages);
        let mut it = match chat.kind {
            Kind::Private => made_up::private_chat(chat.id),
            kind => {
                let mut it = made_up::basic_group_chat(1);
                it.r#type = ChatType::Supergroup(t::ChatTypeSupergroup {
                    supergroup_id: supergroup_id(chat.id),
                    is_channel: kind == Kind::Channel,
                });
                it.id = chat.id;
                it
            }
        };
        it.title = chat.title.into();
        it.photo = face(chat.face.into());
        it.permissions = everything();
        it.last_message = messages.last().cloned();
        it.unread_count = chat.unread as i32;
        let read = messages.len() - 1 - chat.unread;
        it.last_read_inbox_message_id = messages[read].id;
        let last = messages.last().map_or(0, |message| message.id);
        // The newest one in the private chat isn't read yet.
        it.last_read_outbox_message_id = if chat.id == SOFIA { last - 1 } else { last };
        let oldest = messages[messages.len() - FIRST_PAGE - chat.unread].id;
        lock(&ARRIVED)
            .get_or_insert_with(HashMap::new)
            .insert(chat.id, oldest);
        account.messages.insert(chat.id, messages);
        account.chats.push(it);
    }
}

/// A few of each chat, old and new.
fn pin_some(messages: &mut [t::Message]) {
    let count = messages.len();
    for back in [4, 9, 23, 60, 61, 140, 300] {
        if let Some(at) = count.checked_sub(back) {
            messages[at].is_pinned = !messages[at].is_channel_post || back < 100;
        }
    }
}

fn everything() -> t::ChatPermissions {
    t::ChatPermissions {
        can_send_basic_messages: true,
        can_send_audios: true,
        can_send_documents: true,
        can_send_photos: true,
        can_send_videos: true,
        can_send_video_notes: true,
        can_send_voice_notes: true,
        can_send_polls: true,
        can_send_other_messages: true,
        can_add_link_previews: true,
        ..Default::default()
    }
}

/// The groups and the people, before their chats.
pub(crate) fn news() -> Vec<Value> {
    let mut news: Vec<Value> = (2000..2008)
        .map(|id| v(Update::User(t::UpdateUser { user: person(id) })))
        .collect();
    for chat in CHATS.iter().filter(|chat| chat.kind != Kind::Private) {
        let mut group = own_group(supergroup_id(chat.id), chat.members);
        group["is_channel"] = json!(chat.kind == Kind::Channel);
        group["is_slow_mode_enabled"] = json!(false);
        if chat.kind == Kind::Channel {
            group["status"] =
                json!({"@type":"chatMemberStatusMember","tag":"","member_until_date":0});
        }
        news.push(json!({"@type":"updateSupergroup","supergroup":group}));
    }
    news
}

/// Messages around `from_message_id`, the newest first.
fn page<'a>(messages: &'a [t::Message], request: &Value) -> &'a [t::Message] {
    let from = request["from_message_id"].as_i64().unwrap_or_default();
    let newer = -request["offset"].as_i64().unwrap_or_default();
    let limit = request["limit"].as_i64().unwrap_or(50).max(1) as usize;
    let at = match from {
        0 => messages.len(),
        from => messages.partition_point(|message| message.id < from),
    };
    let end = (at + newer.max(0) as usize).min(messages.len());
    &messages[end.saturating_sub(limit)..end]
}

/// Whether a page is still at Telegram, and how long it takes from there.
pub(crate) fn wait_for_history(request: &Value) -> Option<u64> {
    let chat = request["chat_id"].as_i64()?;
    let oldest = *lock(&ARRIVED).as_ref()?.get(&chat)?;
    let from = request["from_message_id"].as_i64().unwrap_or_default();
    let limit = request["limit"].as_i64().unwrap_or(50);
    let is_here = from == 0 && limit <= FIRST_PAGE as i64 || from - limit * STEP >= oldest;
    if request["only_local"] == true || is_here || oldest <= STEP {
        return None;
    }
    Some(350 + from.unsigned_abs() / STEP as u64 * 37 % 450)
}

pub(crate) fn arrived(request: &Value) {
    let chat = request["chat_id"].as_i64().unwrap_or_default();
    let from = request["from_message_id"].as_i64().unwrap_or_default();
    let limit = request["limit"].as_i64().unwrap_or(50);
    if let Some(oldest) = lock(&ARRIVED).as_mut().and_then(|it| it.get_mut(&chat)) {
        let from = if from == 0 { i64::MAX } else { from };
        *oldest = (*oldest).min(from).saturating_sub(limit * STEP).max(1);
    }
}

pub(crate) fn chat_history(messages: &[t::Message], request: &Value) -> Value {
    let chat = request["chat_id"].as_i64().unwrap_or_default();
    let oldest = lock(&ARRIVED)
        .as_ref()
        .and_then(|it| it.get(&chat).copied())
        .unwrap_or_default();
    let is_local = request["only_local"] == true;
    let found: Vec<_> = page(messages, request)
        .iter()
        .rev()
        .filter(|message| !is_local || message.id >= oldest)
        .cloned()
        .map(Some)
        .collect();
    v(Messages::Messages(t::Messages {
        total_count: found.len() as i32,
        messages: found,
    }))
}

/// Somebody answers what was written in a busy chat.
pub(crate) fn somebody_answers(account: &Client, chat: i64, to: i64) {
    let Some(it) = CHATS.iter().find(|it| it.id == chat) else {
        return;
    };
    if it.kind == Kind::Channel {
        return;
    }
    let client = account.id;
    let mut chance = Chance(now() as u64 * 2_654_435_761 + to as u64);
    let sender = match it.kind {
        Kind::Private => chat,
        _ => 2000 + chance.below(8) as i64,
    };
    later(client, 900, move |account| {
        let mut news = vec![json!({
            "@type":"updateChatReadOutbox","chat_id":chat,"last_read_outbox_message_id":to
        })];
        if let Some(it) = account.chats.iter_mut().find(|it| it.id == chat) {
            it.last_read_outbox_message_id = to;
        }
        news.push(typing(chat, sender, "chatActionTyping"));
        news
    });
    later(client, 3200, move |account| {
        let Some(it) = CHATS.iter().find(|it| it.id == chat) else {
            return vec![];
        };
        let id = actions::next_id(account, chat);
        let mut message = made_up::message(chat, id, "");
        let dice = *chance.of(&[0, 5, 9, 33, 47, 52, 62, 75, 78, 81]);
        message.content = next_content(it, id, dice, &mut chance).swap_remove(0);
        message.sender_id = by(sender);
        message.date = now();
        if it.kind == Kind::Group || chance.percent(30) {
            message.reply_to = Some(MessageReplyTo::Message(t::MessageReplyToMessage {
                chat_id: chat,
                message_id: to,
                ..Default::default()
            }));
        }
        let mut news = vec![typing(chat, sender, "chatActionCancel")];
        news.extend(actions::arrive(account, message));
        news
    });
}

fn typing(chat: i64, sender: i64, action: &str) -> Value {
    json!({
        "@type":"updateChatAction","chat_id":chat,"topic_id":null,
        "sender_id":{"@type":"messageSenderUser","user_id":sender},"action":{"@type":action}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histories_are_whole_and_the_same_every_time() {
        for chat in &CHATS {
            let messages = history(chat, 1001);
            assert!(messages.len() >= chat.count);
            assert!(messages.is_sorted_by(|a, b| a.id < b.id && a.date <= b.date));
            let again = history(chat, 1001);
            assert_eq!(
                messages.iter().map(|it| &it.sender_id).collect::<Vec<_>>(),
                again.iter().map(|it| &it.sender_id).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn quotes_stand_where_they_say() {
        let mut found = 0;
        for chat in &CHATS {
            let messages = history(chat, 1001);
            for message in &messages {
                let Some(MessageReplyTo::Message(reply)) = &message.reply_to else {
                    continue;
                };
                let original = messages.iter().find(|it| it.id == reply.message_id);
                let original = original.expect("the original is in the chat");
                if let (Some(quote), MessageContent::MessageText(content)) =
                    (&reply.quote, &original.content)
                {
                    let text: Vec<u16> = content.text.text.encode_utf16().collect();
                    let from = quote.position as usize;
                    let quoted: Vec<u16> = quote.text.text.encode_utf16().collect();
                    assert_eq!(text[from..from + quoted.len()], quoted);
                    found += 1;
                }
            }
        }
        assert!(found > 50);
    }
}
