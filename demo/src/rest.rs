//! What the settings, the search and the pages of a chat ask for besides the chats themselves.
//! The account has little there, but the pages open without an error.

use crate::*;

include!(concat!(env!("OUT_DIR"), "/requests.rs"));

const NAMES: std::ops::Range<i64> = 2000..2008;

pub(crate) fn handle(account: &Client, kind: &str, request: &Value) -> Value {
    let query = request["query"].as_str().unwrap_or_default().to_lowercase();
    match kind {
        "searchChats" | "searchChatsOnServer" => {
            let found = account.chats.iter();
            let found = found.filter(|it| it.title.to_lowercase().contains(&query));
            chats(found.map(|it| it.id).collect())
        }
        "getChats" => chats(account.chats.iter().map(|it| it.id).collect()),
        "getRecentlyOpenedChats" => chats(account.chats.iter().take(8).map(|it| it.id).collect()),
        "getSuitableCommunityChats" | "getChatsForChatFolderInviteLink" => chats(vec![]),
        "searchContacts" => {
            let is_found = |id: &i64| {
                let who = person(*id);
                let name = format!("{} {}", who.first_name, who.last_name);
                name.to_lowercase().contains(&query)
            };
            let ids: Vec<i64> = NAMES.filter(is_found).collect();
            json!({"@type":"users","total_count":ids.len(),"user_ids":ids})
        }
        "getJoinedCommunities" => json!({"@type":"communities","community_ids":[]}),
        "getPhoneNumberInfo" => json!({
            "@type":"phoneNumberInfo",
            "country":{
                "@type":"countryInfo","country_code":"UA","name":"Україна",
                "english_name":"Ukraine","flag_emoji":"🇺🇦","is_hidden":false,
                "calling_codes":["380"]
            },
            "country_calling_code":"380","formatted_phone_number":"00 000 00 01",
            "is_anonymous":false
        }),
        "getBlockedMessageSenders" => {
            json!({"@type":"messageSenders","total_count":0,"senders":[]})
        }
        "getDefaultMessageAutoDeleteTime" => json!({"@type":"messageAutoDeleteTime","time":0}),
        "getAccountTtl" => json!({"@type":"accountTtl","days":548}),
        "getUserPrivacySettingRules" => {
            let is_private = [
                "userPrivacySettingShowPhoneNumber",
                "userPrivacySettingShowBirthdate",
            ];
            let setting = request["setting"]["@type"].as_str().unwrap_or_default();
            let rule = if is_private.contains(&setting) {
                "userPrivacySettingRuleAllowContacts"
            } else {
                "userPrivacySettingRuleAllowAll"
            };
            json!({"@type":"userPrivacySettingRules","rules":[{"@type":rule}]})
        }
        "getNewChatPrivacySettings" => json!({
            "@type":"newChatPrivacySettings","allow_new_chats_from_unknown_users":true,
            "incoming_paid_message_star_count":0
        }),
        "getReadDatePrivacySettings" => {
            json!({"@type":"readDatePrivacySettings","show_read_date":true})
        }
        "getActiveSessions" => sessions(),
        "getRecommendedChatFolders" => {
            json!({"@type":"recommendedChatFolders","chat_folders":[]})
        }
        "getConnectedWebsites" => json!({"@type":"connectedWebsites","websites":[]}),
        "getChatScheduledMessages" => {
            json!({"@type":"messages","total_count":0,"messages":[]})
        }
        "getChatInviteLinks" => {
            json!({"@type":"chatInviteLinks","total_count":0,"invite_links":[]})
        }
        "getChatInviteLinkCounts" => {
            json!({"@type":"chatInviteLinkCounts","invite_link_counts":[]})
        }
        "getChatJoinRequests" => {
            json!({"@type":"chatJoinRequests","total_count":0,"requests":[]})
        }
        "getChatFolderInviteLinks" => {
            json!({"@type":"chatFolderInviteLinks","invite_links":[]})
        }
        "getDefaultEmojiStatuses" | "getThemedEmojiStatuses" => {
            json!({"@type":"emojiStatusCustomEmojis","custom_emoji_ids":[]})
        }
        "getRecentEmojiStatuses" => json!({"@type":"emojiStatuses","emoji_statuses":[]}),
        "getForumTopicDefaultIcons" => json!({"@type":"stickers","stickers":[]}),
        "searchInstalledStickerSets" => {
            json!({"@type":"stickerSets","total_count":0,"sets":[]})
        }
        _ if OK_REQUESTS.binary_search(&kind).is_ok() => ok(),
        _ => err(404, "Not Found"),
    }
}

fn chats(ids: Vec<i64>) -> Value {
    json!({"@type":"chats","total_count":ids.len(),"chat_ids":ids})
}

/// This computer, a phone and a browser.
fn sessions() -> Value {
    const DAY: i32 = 24 * 60 * 60;
    let one = |id: i32, device: &str, app: &str, model: &str, system: &str, age: i32| {
        json!({
            "@type":"session","id":id.to_string(),"is_current":id == 1,
            "is_password_pending":false,"is_unconfirmed":false,"can_accept_secret_chats":true,
            "can_accept_calls":true,"device_type":{"@type":device},"api_id":1,
            "application_name":app,"application_version":"1.0","is_official_application":id != 1,
            "device_model":model,"platform":system,"system_version":"",
            "log_in_date":now() - 90 * DAY,"last_active_date":now() - age,
            "ip_address":"192.0.2.1","location":"Kyiv, Ukraine"
        })
    };
    json!({
        "@type":"sessions","inactive_session_ttl_days":180,
        "sessions":[
            one(1, "sessionDeviceTypeLinux", "Telegnome", "Demo Laptop", "Linux", 0),
            one(2, "sessionDeviceTypeIphone", "Telegram iOS", "iPhone", "iOS", 2 * 60 * 60),
            one(3, "sessionDeviceTypeChrome", "Telegram Web", "Chrome", "Linux", 3 * DAY),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_with_nothing_to_say_are_fine() {
        assert!(OK_REQUESTS.is_sorted());
        for name in ["setChatTitle", "terminateSession", "leaveChat"] {
            assert!(OK_REQUESTS.binary_search(&name).is_ok(), "{name}");
        }
        assert!(OK_REQUESTS.binary_search(&"getMe").is_err());
    }
}
