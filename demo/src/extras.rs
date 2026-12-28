//! Statistics, sticker sets, bots and the log of recent actions.

use crate::*;

pub(crate) fn err(code: i32, m: &str) -> Value {
    json!({"@type":"error","code":code,"message":m})
}

pub(crate) fn ok() -> Value {
    json!({"@type":"ok"})
}

pub(crate) fn v<T: serde::Serialize>(x: T) -> Value {
    serde_json::to_value(x).unwrap()
}

pub(crate) fn auth(state: Value) -> Value {
    json!({"@type":"updateAuthorizationState","authorization_state":state})
}

pub(crate) fn viewers_of(n: i64) -> i64 {
    match n {
        2 => 3,
        3 => 5,
        4 => 6,
        5 => 1,
        7 => 30,
        _ => 0,
    }
}

pub(crate) fn page(mut l: Vec<t::Message>, r: &Value) -> Vec<t::Message> {
    let from = r["from_message_id"].as_i64().unwrap_or(0);
    let newer = -r["offset"].as_i64().unwrap_or(0);
    let mut above = l.clone();
    above.retain(|m| from != 0 && m.id >= from);
    above.truncate(newer.max(0) as usize);
    l.retain(|m| from == 0 || m.id < from);
    l.extend(above);
    l.reverse();
    l
}

pub(crate) fn pattern(e: &str) -> String {
    let (a, b) = e.split_once('@').unwrap_or((e, ""));
    format!("{}***@{b}", a.chars().next().unwrap_or('x'))
}

pub(crate) fn slow_group() -> Value {
    serde_json::from_str(r#"{"@type":"supergroup","id":700,"usernames":null,"date":0,"status":{"@type":"chatMemberStatusCreator","is_anonymous":false,"is_member":true},"member_count":12,"boost_level":0,"has_automatic_translation":false,"has_linked_chat":false,"has_location":false,"sign_messages":false,"show_message_sender":false,"is_hidden_from_chat_lists":false,"join_to_send_messages":false,"join_by_request":false,"is_slow_mode_enabled":true,"is_channel":false,"is_broadcast_group":false,"is_forum":false,"is_direct_messages_group":false,"is_administered_direct_messages_group":false,"verification_status":null,"has_direct_messages_group":false,"has_forum_tabs":false,"has_forum_sidebar":false,"restriction_info":null,"paid_message_star_count":0,"active_story_state":null}"#).unwrap()
}

pub(crate) fn stat_graph(
    kind: &str,
    names: &[(&str, &str, f64)],
    points: i64,
    step: i64,
    wild: f64,
) -> Value {
    let end = 1798329600000i64;
    let xs: Vec<i64> = if step == 0 {
        (0..points).collect()
    } else {
        (0..points).map(|i| end - (points - i) * step).collect()
    };
    let mut columns = vec![Value::Array(
        std::iter::once(json!("x"))
            .chain(xs.iter().map(|x| json!(x)))
            .collect(),
    )];
    let (mut types, mut titles, mut colors) = (json!({"x":"x"}), json!({}), json!({}));
    for (n, (name, color, base)) in names.iter().enumerate() {
        let id = format!("y{n}");
        let f = |i: i64| {
            let i = i as f64;
            let k = n as f64 + 1.0;
            (base
                * (1.0
                    + wild
                        * ((i * 0.21 * k).sin() * 0.5
                            + (i * 0.93 + k).sin() * 0.3
                            + (i * 2.7 * k).cos() * 0.2))
                + if wild < 0.05 { i * base * 0.004 } else { 0.0 })
            .max(0.0)
            .round()
        };
        columns.push(Value::Array(
            std::iter::once(json!(id))
                .chain((0..points).map(|i| json!(f(i) as i64)))
                .collect(),
        ));
        types[&id] = json!(kind);
        titles[&id] = json!(name);
        colors[&id] = json!(color);
    }
    json!({"@type":"statisticalGraphData","json_data":json!({"columns":columns,"types":types,"names":titles,"colors":colors}).to_string(),"zoom_token":if kind == "step" && step > 3600000 { "zoom" } else { "" }})
}

pub(crate) fn stat_value(now: f64, before: f64) -> Value {
    json!({"@type":"statisticalValue","value":now,"previous_value":before,"growth_rate_percentage":0.0})
}

pub(crate) const RED: &str = "RED#E65850";

pub(crate) const GREEN: &str = "GREEN#4BB45A";

pub(crate) const BLUE: &str = "BLUE#3497ED";

pub(crate) const GOLD: &str = "GOLDEN#F5BD25";

pub(crate) const VIOLET: &str = "INDIGO#7F79F3";

pub(crate) const CYAN: &str = "LIGHTBLUE#64ADED";

pub(crate) fn channel_statistics() -> Value {
    const D: i64 = 86400000;
    let sources = [
        ("URL", BLUE, 40.0),
        ("Groups", GREEN, 90.0),
        ("Channels", GOLD, 160.0),
        ("Search", RED, 30.0),
        ("Private Chats", VIOLET, 20.0),
    ];
    let none = json!({"@type":"statisticalGraphError","error_message":""});
    json!({"@type":"chatStatisticsChannel","period":{"@type":"dateRange","start_date":1797700000,"end_date":ago(1798300000)},"member_count":stat_value(128412.0, 126020.0),"mean_message_view_count":stat_value(34120.0, 36011.0),"mean_message_share_count":stat_value(212.0, 180.0),"mean_message_reaction_count":stat_value(641.0, 641.0),"mean_story_view_count":stat_value(0.0, 0.0),"mean_story_share_count":stat_value(0.0, 0.0),"mean_story_reaction_count":stat_value(0.0, 0.0),"enabled_notifications_percentage":38.274,
    "member_count_graph":stat_graph("line", &[("Total followers", BLUE, 90000.0)], 180, D, 0.01),"join_graph":{"@type":"statisticalGraphAsync","token":"join"},"mute_graph":stat_graph("line", &[("Muted", RED, 130.0), ("Unmuted", GREEN, 90.0)], 120, D, 0.8),"view_count_by_hour_graph":stat_graph("line", &[("Dec 21 - 27", BLUE, 900.0), ("Dec 14 - 20", GREEN, 700.0)], 24, 0, 0.7),"view_count_by_source_graph":stat_graph("bar", &sources, 120, D, 0.7),"join_by_source_graph":stat_graph("bar", &sources, 90, D, 0.9),"language_graph":stat_graph("area", &[("Ukrainian", BLUE, 700.0), ("English", GREEN, 210.0), ("Polish", GOLD, 60.0), ("Other", CYAN, 30.0)], 90, D, 0.3),"message_interaction_graph":stat_graph("step", &[("Views", BLUE, 34000.0), ("Shares", GOLD, 210.0)], 90, D, 0.8),"message_reaction_graph":stat_graph("bar", &[("❤", RED, 300.0), ("👍", GOLD, 210.0), ("🔥", VIOLET, 90.0)], 60, D, 0.8),"story_interaction_graph":none,"story_reaction_graph":none,"instant_view_interaction_graph":none,
    "recent_interactions":(3..=8).map(|n| json!({"@type":"chatStatisticsInteractionInfo","object_type":{"@type":"chatStatisticsObjectTypeMessage","message_id":n * 1048576},"view_count":31000 + n * 217,"forward_count":if n == 4 { 0 } else { n * 21 },"reaction_count":if n == 5 { 0 } else { n * 77 }})).collect::<Vec<_>>()})
}

pub(crate) fn group_statistics() -> Value {
    const D: i64 = 86400000;
    json!({"@type":"chatStatisticsSupergroup","period":{"@type":"dateRange","start_date":1797700000,"end_date":ago(1798300000)},"member_count":stat_value(1290.0, 1301.0),"message_count":stat_value(8120.0, 6011.0),"viewer_count":stat_value(811.0, 790.0),"sender_count":stat_value(97.0, 97.0),
    "member_count_graph":stat_graph("line", &[("Total members", BLUE, 900.0)], 180, D, 0.01),"join_graph":stat_graph("line", &[("Joined", GREEN, 12.0), ("Left", RED, 7.0)], 120, D, 0.9),"join_by_source_graph":stat_graph("bar", &[("Invite links", BLUE, 5.0), ("Search", GREEN, 4.0)], 60, D, 0.9),"language_graph":stat_graph("area", &[("Ukrainian", BLUE, 700.0), ("English", GREEN, 210.0)], 90, D, 0.3),"message_content_graph":stat_graph("bar", &[("Text", BLUE, 700.0), ("Photo", GREEN, 90.0), ("Voice", GOLD, 40.0)], 90, D, 0.7),"action_graph":{"@type":"statisticalGraphError","error_message":"Not enough data"},"day_graph":stat_graph("line", &[("Messages", BLUE, 90.0)], 24, 0, 0.7),"week_graph":stat_graph("area", &[("Mon", BLUE, 90.0), ("Tue", GREEN, 80.0), ("Wed", GOLD, 80.0), ("Thu", RED, 85.0), ("Fri", VIOLET, 120.0), ("Sat", CYAN, 150.0), ("Sun", GREEN, 140.0)], 12, 7 * D, 0.3),
    "top_senders":(0..14).map(|i| json!({"@type":"chatStatisticsMessageSenderInfo","user_id":2001 + i,"sent_message_count":900 - i * 60,"average_character_count":if i == 1 { 0 } else { 31 + i }})).collect::<Vec<_>>(),"top_administrators":[{"@type":"chatStatisticsAdministratorActionsInfo","user_id":2003,"deleted_message_count":41,"banned_user_count":2,"restricted_user_count":0}],"top_inviters":[{"@type":"chatStatisticsInviterInfo","user_id":2004,"added_member_count":21}]})
}

pub(crate) fn info_with_statistics() -> Value {
    let mut x = slow_info(0.0);
    x["slow_mode_delay"] = json!(0);
    x["can_get_statistics"] = json!(true);
    x["member_count"] = json!(128412);
    x["description"] = json!("Trails, huts and weather of the Carpathians");
    x["can_get_members"] = json!(false);
    x
}

pub(crate) fn slow_info(left: f64) -> Value {
    let mut x: Value = serde_json::from_str(r#"{"@type":"supergroupFullInfo","photo":null,"community_id":0,"description":"","member_count":12,"administrator_count":3,"restricted_count":0,"banned_count":0,"linked_chat_id":0,"direct_messages_chat_id":0,"slow_mode_delay":30,"slow_mode_delay_expires_in":0,"can_enable_paid_messages":false,"can_enable_paid_reaction":false,"can_get_members":true,"has_hidden_members":false,"can_hide_members":false,"can_set_sticker_set":false,"can_set_location":false,"can_get_statistics":false,"can_get_revenue_statistics":false,"can_get_star_revenue_statistics":false,"can_send_gift":false,"can_toggle_aggressive_anti_spam":false,"is_all_history_available":false,"can_have_sponsored_messages":false,"has_aggressive_anti_spam_enabled":false,"has_paid_media_allowed":false,"has_pinned_stories":false,"gift_count":0,"my_boost_count":0,"unrestrict_boost_count":0,"outgoing_paid_message_star_count":0,"sticker_set_id":"0","custom_emoji_sticker_set_id":"0","location":null,"invite_link":null,"guard_bot_user_id":0,"bot_commands":[],"bot_verification":null,"main_profile_tab":null,"share_theme":null,"upgraded_from_basic_group_id":0,"upgraded_from_max_message_id":0}"#).unwrap();
    x["slow_mode_delay_expires_in"] = json!(left);
    x
}

pub(crate) fn text(r: &Value, k: &str) -> String {
    r[k].as_str().unwrap_or("").to_owned()
}

pub(crate) fn picture_sticker(set: i64, i: i64) -> Value {
    json!({"@type":"sticker","id":(set * 100 + i).to_string(),"set_id":set.to_string(),"width":512,"height":512,"emoji":"🙂","format":{"@type":"stickerFormatWebp"},"full_type":{"@type":"stickerFullTypeRegular","premium_animation":null},"thumbnail":null,"sticker":filed(asset(&format!("sticker{}.webp", (set + i) % 4)), (set * 100 + i) as i32)})
}

/// A whole set. Every fifth one of a regular set moves.
pub(crate) fn sticker_set(c: &Client, id: i64) -> Value {
    let is_emoji = id >= 910;
    let kind = if is_emoji {
        json!({"@type":"stickerTypeCustomEmoji"})
    } else {
        json!({"@type":"stickerTypeRegular"})
    };
    let is_in = |list| sets_of(c, list, &kind).contains(&id);
    let mut set = set_info(id, is_in("on"), is_in("old"), &kind);
    let count = set["size"].as_i64().unwrap_or_default();
    let stickers = (0..count).map(|at| {
        let mut sticker = picture_sticker(id, at);
        if is_emoji {
            sticker["full_type"] = json!({"@type":"stickerFullTypeCustomEmoji","custom_emoji_id":sticker["id"],"needs_repainting":false});
        } else if at % 5 == 4 {
            sticker["format"] = json!({"@type":"stickerFormatTgs"});
            sticker["sticker"] = filed(asset("burst.tgs"), (id * 100 + at) as i32);
        }
        sticker
    });
    set["stickers"] = stickers.collect();
    set["emojis"] = (0..count)
        .map(|_| json!({"@type":"emojis","emojis":["🙂"]}))
        .collect();
    set["@type"] = json!("stickerSet");
    set
}

pub(crate) fn set_info(id: i64, installed: bool, archived: bool, kind: &Value) -> Value {
    let names = [
        "Cats of Kyiv",
        "Hiking Club",
        "A pack with a really very long name that cannot fit into one line",
        "Bears",
        "Office Life",
        "Snow",
        "Trains",
        "Coffee",
        "Memes 2026",
    ];
    json!({"@type":"stickerSetInfo","id":id.to_string(),"title":names[id as usize % 9],"name":format!("set{id}"),"thumbnail":null,"thumbnail_outline":null,"is_owned":false,"is_installed":installed,"is_archived":archived,"is_official":id % 4 == 0,"sticker_type":kind,"needs_repainting":false,"is_allowed_as_chat_emoji_status":false,"is_viewed":id % 2 == 0,"size":20 + id % 7,"covers":(0..5).map(|i| picture_sticker(id, i)).collect::<Vec<_>>()})
}

pub(crate) static GONE: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(vec![]);

pub(crate) static FOUND: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(vec![]);

pub(crate) fn sets_of(c: &Client, list: &str, kind: &Value) -> Vec<i64> {
    let custom = kind["@type"] == "stickerTypeCustomEmoji";
    let key = format!("{list}{custom}");
    c.options
        .get(&key)
        .and_then(|x| {
            x.as_array()
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
        })
        .unwrap_or_else(|| match (list, custom) {
            ("on", false) => (900..905).collect(),
            ("on", true) => vec![910, 911],
            ("old", false) => vec![905, 906],
            ("new", false) => vec![906, 907, 908],
            _ => vec![],
        })
}

pub(crate) fn keep_sets(c: &mut Client, list: &str, kind: &Value, ids: Vec<i64>) {
    let custom = kind["@type"] == "stickerTypeCustomEmoji";
    c.options.insert(format!("{list}{custom}"), json!(ids));
}

pub(crate) fn installed_update(c: &Client, kind: &Value) -> Value {
    json!({"@type":"updateInstalledStickerSets","sticker_type":kind,"sticker_set_ids":sets_of(c, "on", kind).iter().map(i64::to_string).collect::<Vec<_>>()})
}

pub(crate) fn scope_settings(c: &Client, scope: &Value) -> Value {
    c.options.get(&format!("scope{}", scope["@type"])).cloned().unwrap_or(json!({"@type":"scopeNotificationSettings","mute_for":if scope["@type"] == "notificationSettingsScopeChannelChats" { 2147483647 } else { 0 },"sound_id":"-1","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"-1","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}))
}

pub(crate) fn tone(id: i64, name: &str) -> Value {
    json!({"@type":"notificationSound","id":id.to_string(),"duration":2,"date":1700000000,"title":name,"data":"","sound":filed(asset("tone.ogg"), 7900 + id as i32)})
}

pub(crate) fn tones(c: &Client) -> Vec<Value> {
    c.options
        .get("tones")
        .and_then(|x| x.as_array().cloned())
        .unwrap_or_else(|| vec![tone(11, "Bell"), tone(12, "Water Drop"), tone(13, "")])
}

pub(crate) fn gif_bot() -> t::User {
    let mut u = made_up::user(8001);
    u.first_name = "GIF Search".into();
    u.last_name = String::new();
    u.usernames = Some(t::Usernames {
        active_usernames: vec!["gif".into()],
        disabled_usernames: vec![],
        editable_username: "gif".into(),
        collectible_usernames: vec![],
        ..Default::default()
    });
    u.r#type = UserType::Bot(t::UserTypeBot {
        is_inline: true,
        inline_query_placeholder: "Search GIFs".into(),
        ..Default::default()
    });
    u
}

pub(crate) fn places_bot() -> t::User {
    let mut u = gif_bot();
    u.id = 8003;
    u.first_name = "Places Nearby".into();
    u.usernames.as_mut().unwrap().active_usernames = vec!["places".into()];
    if let UserType::Bot(b) = &mut u.r#type {
        b.need_location = true;
    }
    u
}

pub(crate) fn wiki_bot() -> t::User {
    let mut u = gif_bot();
    u.id = 8002;
    u.first_name = "Wikipedia".into();
    u.usernames.as_mut().unwrap().active_usernames = vec!["wiki".into()];
    u
}

pub(crate) fn clip(i: i64) -> Value {
    let (w, h) = [(480, 270), (270, 480), (320, 320)][i as usize % 3];
    let pic = ["wide_m", "tall_m", "square_m"][i as usize % 3];
    json!({"@type":"animation","duration":4,"width":w,"height":h,"file_name":"a.mp4","mime_type":"video/mp4","has_stickers":false,"minithumbnail":null,"thumbnail":{"@type":"thumbnail","format":{"@type":"thumbnailFormatJpeg"},"width":w,"height":h,"file":filed(asset(&format!("{pic}.jpg")), 7700 + i as i32)},"animation":filed(asset(["ball.mp4", "upright.mp4"][(i % 3 == 1) as usize]), 7800 + i as i32)})
}

pub(crate) fn answers(bot: i64, query: &str, from: i64) -> Value {
    let list: Vec<Value> = if query == "nothing" {
        vec![]
    } else if bot == 8001 {
        (from..from + 12).map(|i| json!({"@type":"inlineQueryResultAnimation","id":format!("g{i}"),"animation":clip(i),"title":""})).collect()
    } else {
        (0..6).map(|i| json!({"@type":"inlineQueryResultArticle","id":format!("w{i}"),"url":"https://uk.wikipedia.org","title":format!("{query} — стаття {i}"),"description":if i == 2 { "" } else { "Опис статті, який може бути досить довгим, щоб не вміститися в один рядок списку результатів" },"thumbnail":if i % 2 == 0 { json!({"@type":"thumbnail","format":{"@type":"thumbnailFormatJpeg"},"width":320,"height":320,"file":filed(asset("square_m.jpg"), 7690)}) } else { Value::Null }})).collect()
    };
    json!({"@type":"inlineQueryResults","inline_query_id":"77","button":if bot == 8002 { json!({"@type":"inlineQueryResultsButton","text":"Choose a language","type":{"@type":"inlineQueryResultsButtonTypeStartBot","parameter":"lang"}}) } else { Value::Null },"results":list,"next_offset":if bot == 8001 && from < 24 && query != "nothing" { (from + 12).to_string() } else { String::new() }})
}

pub(crate) fn event(id: i64, who: i64, action: Value) -> Value {
    json!({"@type":"chatEvent","id":id.to_string(),"date":ago(1798300000) - (40 - id as i32) * 9000,"member_id":v(by(who)),"action":action})
}

pub(crate) fn event_log(c: &Client, r: &Value) -> Value {
    let msg = |n: i64, x: &str| {
        let mut m = made_up::message(SLOW, n * 1048576, x);
        m.sender_id = by(2003);
        v(m)
    };
    let st = |x: &str| json!({"@type":x,"member_until_date":0});
    let limited = |until: i32| json!({"@type":"chatMemberStatusRestricted","is_member":true,"restricted_until_date":until,"permissions":v(t::ChatPermissions { can_send_basic_messages: true, ..Default::default() })});
    let all: Vec<Value> = vec![
        event(
            30,
            2001,
            json!({"@type":"chatEventMessageDeleted","message":msg(9, "This one is gone now"),"can_report_anti_spam_false_positive":false}),
        ),
        event(34, 2001, {
            let mut m = pictures(SLOW)[1].clone();
            m.sender_id = by(2003);
            json!({"@type":"chatEventMessageDeleted","message":v(m),"can_report_anti_spam_false_positive":false})
        }),
        event(33, 2001, {
            let mut m = pictures(SLOW)[2].clone();
            m.sender_id = by(2003);
            json!({"@type":"chatEventMessageDeleted","message":v(m),"can_report_anti_spam_false_positive":false})
        }),
        event(32, 2001, {
            let mut m = c
                .messages
                .get(&FILMS)
                .cloned()
                .unwrap_or_default()
                .pop()
                .unwrap_or_else(|| made_up::message(FILMS, 1, "?"));
            m.sender_id = by(2002);
            json!({"@type":"chatEventMessageDeleted","message":v(m),"can_report_anti_spam_false_positive":false})
        }),
        event(
            29,
            2003,
            json!({"@type":"chatEventMessageEdited","old_message":msg(8, "Meet at 9:00"),"new_message":msg(8, "Meet at 10:00 near the station")}),
        ),
        event(
            28,
            2001,
            json!({"@type":"chatEventMessagePinned","message":msg(8, "Meet at 10:00 near the station")}),
        ),
        event(
            27,
            2001,
            json!({"@type":"chatEventTitleChanged","old_title":"Talk","new_title":"Slow Talk"}),
        ),
        event(
            26,
            2001,
            json!({"@type":"chatEventDescriptionChanged","old_description":"","new_description":"We talk slowly here"}),
        ),
        event(25, 2004, json!({"@type":"chatEventMemberJoined"})),
        event(
            24,
            2001,
            json!({"@type":"chatEventMemberInvited","user_id":2005,"status":st("chatMemberStatusMember")}),
        ),
        event(23, 2006, json!({"@type":"chatEventMemberLeft"})),
        event(
            22,
            2001,
            json!({"@type":"chatEventMemberRestricted","member_id":v(by(2007)),"old_status":st("chatMemberStatusMember"),"new_status":limited(ago(1798900000))}),
        ),
        event(
            21,
            2001,
            json!({"@type":"chatEventMemberRestricted","member_id":v(by(2002)),"old_status":st("chatMemberStatusMember"),"new_status":{"@type":"chatMemberStatusBanned","banned_until_date":0}}),
        ),
        event(
            20,
            2001,
            json!({"@type":"chatEventSlowModeDelayChanged","old_slow_mode_delay":0,"new_slow_mode_delay":30}),
        ),
        event(
            19,
            2001,
            json!({"@type":"chatEventIsAllHistoryAvailableToggled","is_all_history_available":true}),
        ),
        event(
            18,
            2001,
            json!({"@type":"chatEventInvitesToggled","can_invite_users":false}),
        ),
        event(
            17,
            2001,
            json!({"@type":"chatEventUsernameChanged","old_username":"","new_username":"slowtalk"}),
        ),
        event(
            16,
            2001,
            json!({"@type":"chatEventMessageAutoDeleteTimeChanged","old_message_auto_delete_time":0,"new_message_auto_delete_time":86400}),
        ),
    ];
    let _ = c;
    let from: i64 = r["from_event_id"]
        .as_str()
        .and_then(|x| x.parse().ok())
        .or(r["from_event_id"].as_i64())
        .unwrap_or(0);
    let q = text(r, "query").to_lowercase();
    let f = &r["filters"];
    let kinds = [
        ("message_deletions", "chatEventMessageDeleted"),
        ("message_edits", "chatEventMessageEdited"),
        ("message_pins", "chatEventMessagePinned"),
        ("member_joins", "chatEventMemberJoined"),
        ("member_leaves", "chatEventMemberLeft"),
        ("member_invites", "chatEventMemberInvited"),
        ("member_restrictions", "chatEventMemberRestricted"),
    ];
    let list: Vec<Value> = all
        .into_iter()
        .filter(|e| from == 0 || e["id"].as_str().unwrap().parse::<i64>().unwrap() < from)
        .filter(|e| q.is_empty() || e.to_string().to_lowercase().contains(&q))
        .filter(|e| {
            if f.is_null() {
                return true;
            }
            let k = &e["action"]["@type"];
            match kinds.iter().find(|(_, x)| k == *x) {
                Some((name, _)) => f[*name] == true,
                None => f["info_changes"] == true || f["setting_changes"] == true,
            }
        })
        .collect();
    json!({"@type":"chatEvents","events":list})
}

pub(crate) static FAVORITES: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub(crate) static SLOW_EDIT: Mutex<Option<Value>> = Mutex::new(None);
