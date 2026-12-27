use std::collections::HashSet;

use gettextrs::ngettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::FailedToAddMembers;
use tdlib_rs::functions;

use super::Group;
use crate::features::contacts::load;
use crate::features::folder_editor::chat_picker;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

/// Telegram adds at most this many people at once.
const LIMIT: usize = 200;
/// How many of the last messages someone new sees in a basic group.
const SHOWN_MESSAGES: i32 = 100;

/// Lets the user pick contacts and adds them. `on_done` gets what went wrong, if anything.
pub(super) fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    group: Group,
    on_done: impl Fn(Option<String>) + Clone + 'static,
) {
    let (parent, store) = (parent.clone(), store.clone());
    relm4::spawn_local(async move {
        let contacts = match contacts(&store).await {
            Ok(contacts) => contacts,
            Err(error) => return on_done(Some(error.to_string())),
        };
        let request = chat_picker::Request {
            title: if group.is_channel {
                gettextrs::gettext("Add Subscribers")
            } else {
                gettextrs::gettext("Add Members")
            },
            picked: Vec::new(),
            among: Some(contacts),
            limit: LIMIT,
        };
        chat_picker::present(&parent, &store, request, move |user_ids| {
            if user_ids.is_empty() {
                return;
            }
            let on_done = on_done.clone();
            relm4::spawn_local(async move {
                on_done(match add(group, user_ids).await {
                    Ok(0) => None,
                    Ok(refused) => Some(
                        ngettext(
                            "{count} person can only join by an invite link",
                            "{count} people can only join by an invite link",
                            refused as u32,
                        )
                        .replace("{count}", &refused.to_string()),
                    ),
                    Err(error) => Some(error.to_string()),
                });
            });
        });
    });
}

/// The contacts' chats, which the picker shows: a private chat has its user's id.
/// The people the user can pick, each with a private chat for the picker to show.
pub async fn contacts(store: &SharedStore) -> Result<Vec<i64>, TdError> {
    let known: HashSet<i64> = store.borrow().users.keys().copied().collect();
    let fetched = load::fetch(known).await?;
    let ids = load::cache(store, fetched);
    for &id in &ids {
        if !store.borrow().chats.contains_key(&id) {
            // `force` answers from memory; someone who can't be reached is left out.
            let _ = call(functions::create_private_chat(id, true, client_id())).await;
        }
    }
    Ok(ids)
}

/// How many of them Telegram didn't let the user add.
async fn add(group: Group, user_ids: Vec<i64>) -> Result<usize, TdError> {
    let refused = |FailedToAddMembers::FailedToAddMembers(failed)| {
        let failed: tdlib_rs::types::FailedToAddMembers = failed;
        failed.failed_to_add_members.len()
    };
    if !group.is_basic() {
        let request = functions::add_chat_members(group.chat_id, user_ids, client_id());
        return call(request).await.map(refused);
    }
    let mut count = 0;
    for user_id in user_ids {
        let request =
            functions::add_chat_member(group.chat_id, user_id, SHOWN_MESSAGES, client_id());
        count += call(request).await.map(refused)?;
    }
    Ok(count)
}
