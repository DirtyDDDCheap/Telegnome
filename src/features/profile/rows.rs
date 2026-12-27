use std::future::Future;
use std::pin::Pin;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{self, ChatType, UserType};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, FormattedText};

use crate::features::bot::location_access;
use crate::libs::tdlib;
use crate::modules::store::{SharedStore, Store};
use crate::modules::{markup, phone};

/// Centres the 16 px icon in a row of two lines.
const ICON_TOP: i32 = 18;

/// A profile detail row: username (copies its link), phone (formatted once TDLib answers), or
/// any other value (copies itself).
pub fn detail_row(key: &str, value: &str, toasts: &adw::ToastOverlay) -> adw::ActionRow {
    let row = match key {
        "Username" => copy_row(
            "ggram-person-symbolic",
            &gettext("Username"),
            value,
            &format!("https://t.me/{}", value.trim_start_matches('@')),
            toasts,
        ),
        _ => copy_row(
            "call-start-symbolic",
            &gettext("Phone"),
            value,
            value,
            toasts,
        ),
    };
    if key == "Phone" {
        spawn_phone_format(&row, value);
    }
    row
}

/// The group shows from its first row on: an empty one would leave a gap.
pub fn add(group: &adw::PreferencesGroup, row: &impl IsA<gtk::Widget>) {
    group.add(row);
    group.set_visible(true);
}

/// Adds the bio or description once TDLib answers; the group may already be off screen.
pub fn add_about(group: &adw::PreferencesGroup, chat: &Chat, toasts: &adw::ToastOverlay) {
    let Some((label, request)) = about_request(&chat.r#type) else {
        return;
    };
    let (group, toasts) = (group.clone(), toasts.clone());
    relm4::spawn_local(async move {
        let Some(text) = request.await.filter(|text| !text.text.is_empty()) else {
            return;
        };
        add(&group, &about_row(&label, &text, &toasts));
    });
}

/// Adds the community that the chat is part of, once TDLib answers.
pub fn add_community(
    group: &adw::PreferencesGroup,
    chat: &Chat,
    store: &SharedStore,
    on_open: impl Fn(i64) + 'static,
) {
    let (chat_type, client_id) = (chat.r#type.clone(), tdlib::client_id());
    let (group, store) = (group.clone(), store.clone());
    relm4::spawn_local(async move {
        let id = match chat_type {
            ChatType::Supergroup(t) => {
                functions::get_supergroup_full_info(t.supergroup_id, client_id)
                    .await
                    .map(|enums::SupergroupFullInfo::SupergroupFullInfo(info)| info.community_id)
            }
            ChatType::Private(t) => functions::get_user_full_info(t.user_id, client_id)
                .await
                .map(|enums::UserFullInfo::UserFullInfo(info)| info.community_id),
            _ => return,
        };
        let Some(id) = id.ok().filter(|&id| id != 0) else {
            return;
        };
        let store = store.borrow();
        let Some(community) = store.communities.get(id) else {
            return;
        };
        let row = adw::ActionRow::builder()
            .title(gettext("Community"))
            .subtitle(&community.name)
            .use_markup(false)
            .activatable(true)
            .build();
        row.add_css_class("property");
        row.add_prefix(&gtk::Image::from_icon_name("ggram-users-symbolic"));
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        row.connect_activated(move |_| on_open(id));
        add(&group, &row);
    });
}

/// For a bot that asks for the location, whether it gets it.
pub fn add_location_access(group: &adw::PreferencesGroup, chat: &Chat, store: &Store) {
    let ChatType::Private(ref private) = chat.r#type else {
        return;
    };
    let id = private.user_id;
    let user = store.users.get(&id).map(|user| &user.r#type);
    if !matches!(user, Some(UserType::Bot(bot)) if bot.is_inline && bot.need_location) {
        return;
    }
    let row = adw::SwitchRow::builder()
        .title(gettext("Share My Location"))
        .subtitle(gettext("Each time you ask the bot something from any chat"))
        .active(location_access::of(id) == Some(true))
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("ggram-location-symbolic"));
    row.connect_active_notify(move |row| location_access::set(id, row.is_active()));
    add(group, &row);
}

fn spawn_phone_format(row: &adw::ActionRow, phone: &str) {
    let (row, phone) = (row.clone(), phone.to_owned());
    relm4::spawn_local(async move { row.set_subtitle(&phone::format(&phone).await) });
}

fn copy_row(
    icon: &str,
    label: &str,
    value: &str,
    copy: &str,
    toasts: &adw::ToastOverlay,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(label)
        .subtitle(value)
        .use_markup(false)
        .activatable(true)
        .build();
    row.add_css_class("property");
    let image = gtk::Image::from_icon_name(icon);
    // Beside the first lines, also of a long text.
    image.set_valign(gtk::Align::Start);
    image.set_margin_top(ICON_TOP);
    row.add_prefix(&image);

    let (copy, toasts) = (copy.to_owned(), toasts.clone());
    row.connect_activated(move |row| {
        row.clipboard().set_text(&copy);
        toasts.add_toast(adw::Toast::new(&gettext("Copied to clipboard")));
    });
    row
}

/// Names and links in the text can be clicked, a click beside them copies all of it.
fn about_row(title: &str, text: &FormattedText, toasts: &adw::ToastOverlay) -> adw::ActionRow {
    let row = copy_row("ggram-info-symbolic", title, "", &text.text, toasts);
    row.set_title("");
    relm4::view! {
        content = gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 3,
            set_hexpand: true,
            set_margin_top: 5,
            set_margin_bottom: 8,

            gtk::Label {
                add_css_class: "caption",
                add_css_class: "dim-label",
                set_xalign: 0.0,
                set_label: title,
            },
            gtk::Label {
                set_xalign: 0.0,
                set_wrap: true,
                set_wrap_mode: gtk::pango::WrapMode::WordChar,
                set_markup: &markup::formatted(text),
                connect_activate_link => |label, uri| {
                    let _ = label.activate_action("profile.link", Some(&uri.to_variant()));
                    glib::Propagation::Stop
                },
            },
        }
    }
    row.add_suffix(&content);
    // The row's own empty title would take half of the width.
    let header = row.child().and_then(|header| header.first_child());
    std::iter::successors(header, gtk::Widget::next_sibling)
        .filter(|part| part.has_css_class("title"))
        .for_each(|title| title.set_visible(false));
    row
}

/// A group's description comes without its links.
async fn with_links(text: String) -> FormattedText {
    let found = functions::get_text_entities(text.clone(), tdlib::client_id()).await;
    let entities = match found {
        Ok(enums::TextEntities::TextEntities(found)) => found.entities,
        Err(_) => Vec::new(),
    };
    FormattedText { text, entities }
}

type AboutRequest = Pin<Box<dyn Future<Output = Option<FormattedText>>>>;

/// The bio or description, empty when there is none; `None` when it can't be loaded.
pub fn about_request(chat_type: &ChatType) -> Option<(String, AboutRequest)> {
    let client_id = tdlib::client_id();

    match *chat_type {
        ChatType::Private(ref t) => {
            let user_id = t.user_id;
            Some((
                gettext("Bio"),
                Box::pin(async move {
                    let Ok(enums::UserFullInfo::UserFullInfo(info)) =
                        functions::get_user_full_info(user_id, client_id).await
                    else {
                        return None;
                    };
                    Some(info.bio.unwrap_or_default())
                }),
            ))
        }
        ChatType::Supergroup(ref t) => {
            let supergroup_id = t.supergroup_id;
            Some((
                gettext("Description"),
                Box::pin(async move {
                    let Ok(enums::SupergroupFullInfo::SupergroupFullInfo(info)) =
                        functions::get_supergroup_full_info(supergroup_id, client_id).await
                    else {
                        return None;
                    };
                    Some(with_links(info.description).await)
                }),
            ))
        }
        ChatType::BasicGroup(ref t) => {
            let basic_group_id = t.basic_group_id;
            Some((
                gettext("Description"),
                Box::pin(async move {
                    let Ok(enums::BasicGroupFullInfo::BasicGroupFullInfo(info)) =
                        functions::get_basic_group_full_info(basic_group_id, client_id).await
                    else {
                        return None;
                    };
                    Some(with_links(info.description).await)
                }),
            ))
        }
        ChatType::Secret(_) => None,
    }
}
