//! Communities: several groups, channels and bots under one name. The dialogs to make and to
//! manage one; the list of its chats is in the sidebar.

mod add;
mod admins;
mod edit;
mod frame;
mod removed;
mod requests;
mod rows;

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gio};
use tdlib_rs::enums::{Chats, Communities as Joined, CommunityFullInfo};
use tdlib_rs::functions;

use crate::components::widgets::{IdAction, id_actions};
use crate::features::folder_editor::chat_picker;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::communities;
use crate::modules::store::SharedStore;

pub use add::group_rows;
pub use edit::present as edit;
pub use requests::present as review_requests;

pub const ACTION_GROUP: &str = "community";

/// Asks Telegram for the chats of a community and puts them into the store.
pub async fn load(store: &SharedStore, id: i64) -> Result<(), TdError> {
    let request = functions::get_community_full_info(id, client_id());
    let CommunityFullInfo::CommunityFullInfo(info) = call(request).await?;
    store.borrow_mut().communities.set_full(id, info);
    Ok(())
}

/// The communities themselves arrive as updates before the answer does.
pub async fn load_joined() -> Result<Vec<i64>, TdError> {
    let Joined::Communities(joined) = call(functions::get_joined_communities(client_id())).await?;
    Ok(joined.community_ids)
}

#[derive(Clone, Copy)]
enum Action {
    Mute(i64),
    Group(i64),
    Ungroup(i64),
}

const ACTIONS: &[IdAction<Action>] = &[
    IdAction {
        name: "mute",
        msg: Action::Mute,
    },
    IdAction {
        name: "group",
        msg: Action::Group,
    },
    IdAction {
        name: "ungroup",
        msg: Action::Ungroup,
    },
];

/// What the menus of a community in the sidebar need, by its id.
pub fn actions(
    store: &SharedStore,
    parent: &impl IsA<gtk::Widget>,
    on_error: impl Fn(String) + 'static,
) -> gio::SimpleActionGroup {
    let (store, parent) = (store.clone(), parent.downgrade());
    let on_error: Rc<dyn Fn(String)> = Rc::new(on_error);
    id_actions(ACTIONS, move |action| match action {
        Action::Mute(id) => {
            let store = store.borrow();
            let Some(info) = store.communities.full(id) else {
                return;
            };
            let settings = info.notification_settings.clone();
            let is_muted = store.communities.is_muted(id);
            run(communities::set_muted(id, settings, !is_muted), &on_error);
        }
        Action::Group(id) => run(communities::set_collapsed(id, true), &on_error),
        Action::Ungroup(id) => {
            let Some(parent) = parent.upgrade() else {
                return;
            };
            ask(
                &parent,
                &gettext("Ungroup Chats?"),
                &gettext("Chats from this community will appear separately in your chat list."),
                &gettext("_Ungroup"),
                {
                    let on_error = on_error.clone();
                    move || run(communities::set_collapsed(id, false), &on_error)
                },
            );
        }
    })
}

/// A question about something that can be undone, unlike those of `widgets::confirm`.
fn ask(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    accept: &str,
    on_accept: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("accept", accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("accept"), move |_, _| on_accept());
    dialog.present(Some(parent));
}

fn run(
    request: impl Future<Output = Result<(), TdError>> + 'static,
    on_error: &Rc<dyn Fn(String)>,
) {
    let on_error = on_error.clone();
    relm4::spawn_local(async move {
        if let Err(error) = request.await {
            on_error(error.to_string());
        }
    });
}

/// Lets the user pick one of the own chats, then asks who will see it and adds it.
pub fn add_chat(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    community_id: i64,
    on_done: impl Fn(String) + 'static,
) {
    let (parent, store) = (parent.clone(), store.clone());
    let on_done: Rc<dyn Fn(String)> = Rc::new(on_done);
    relm4::spawn_local(async move {
        let request = functions::get_suitable_community_chats(client_id());
        let among = match call(request).await {
            Ok(Chats::Chats(chats)) => chats.chat_ids,
            Err(error) => return on_done(error.to_string()),
        };
        if among.is_empty() {
            return on_done(gettext("You have no group or channel of your own to add"));
        }
        let request = chat_picker::Request {
            title: gettext("Add a Chat"),
            picked: Vec::new(),
            among: Some(among),
            limit: 1,
        };
        let opened = parent.clone();
        let known = store.clone();
        chat_picker::present(&parent, &store, request, move |picked| {
            if let Some(&chat_id) = picked.first() {
                add::present(&opened, &known, community_id, chat_id, on_done.clone());
            }
        });
    });
}
