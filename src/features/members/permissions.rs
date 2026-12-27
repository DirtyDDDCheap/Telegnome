//! What everybody in a group may do.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::functions;
use tdlib_rs::types::ChatPermissions;

use super::load::Details;
use super::rights::{self, Permission};
use super::{Group, own_place};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

/// The only delays Telegram takes, in seconds.
const DELAYS: [i32; 7] = [0, 10, 30, 60, 300, 900, 3600];

/// One row per permission; `on_change` runs when the user flips one.
pub(super) fn switches(
    group: Group,
    permissions: &Rc<RefCell<ChatPermissions>>,
    can_change: impl Fn(&Permission) -> bool,
    on_change: impl Fn() + Clone + 'static,
) -> Vec<adw::SwitchRow> {
    rights::permissions(group)
        .into_iter()
        .map(|permission| {
            let is_open = can_change(permission);
            let row = adw::SwitchRow::builder()
                .title((permission.label)())
                .use_markup(false)
                .active(is_open && permission.is_on(&permissions.borrow()))
                .sensitive(is_open)
                .build();
            let (permissions, on_change) = (permissions.clone(), on_change.clone());
            row.connect_active_notify(move |row| {
                *(permission.flag)(&mut permissions.borrow_mut()) = row.is_active();
                on_change();
            });
            row
        })
        .collect()
}

struct Saved {
    permissions: ChatPermissions,
    delay: i32,
    is_history_visible: bool,
}

/// `extra` goes below the switches.
pub(super) fn page(
    store: &SharedStore,
    group: Group,
    details: Details,
    extra: Option<adw::PreferencesGroup>,
) -> Option<adw::NavigationPage> {
    let (_, everyone) = own_place(&store.borrow(), group)?;
    let saved = Rc::new(RefCell::new(Saved {
        permissions: everyone.clone(),
        delay: details.slow_mode_delay,
        is_history_visible: details.is_history_visible,
    }));

    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let content = adw::PreferencesPage::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&content));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));

    let permissions = Rc::new(RefCell::new(everyone));
    let what = adw::PreferencesGroup::builder()
        .title(gettext("What Can Members of This Group Do?"))
        .build();
    let can_save = save.clone();
    let on_change = move || can_save.set_sensitive(true);
    for row in switches(group, &permissions, |_| true, on_change.clone()) {
        what.add(&row);
    }
    content.add(&what);

    let labels: Vec<String> = DELAYS.into_iter().map(delay_label).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let picked = DELAYS
        .iter()
        .position(|delay| *delay == details.slow_mode_delay);
    let delay = adw::ComboRow::builder()
        .title(gettext("Slow Mode"))
        .subtitle(gettext(
            "How long members wait before they can send another message",
        ))
        .model(&gtk::StringList::new(&labels))
        .selected(picked.unwrap_or_default() as u32)
        .build();
    let history = adw::SwitchRow::builder()
        .title(gettext("Chat History for New Members"))
        .subtitle(gettext("New members see messages sent before they joined"))
        .active(details.is_history_visible)
        .build();
    if !group.is_basic() {
        let changed = on_change.clone();
        delay.connect_selected_notify(move |_| changed());
        history.connect_active_notify(move |_| on_change());
        let more = adw::PreferencesGroup::new();
        more.add(&delay);
        // Everybody can read a public group, and one with topics.
        if !group.is_forum && !is_public(store, group) {
            more.add(&history);
        }
        content.add(&more);
    }
    if let Some(extra) = extra {
        content.add(&extra);
    }

    save.connect_clicked(move |save| {
        let typed = Saved {
            permissions: permissions.borrow().clone(),
            delay: DELAYS
                .get(delay.selected() as usize)
                .copied()
                .unwrap_or_default(),
            is_history_visible: history.is_active(),
        };
        save.set_sensitive(false);
        let (save, toasts, saved) = (save.clone(), toasts.clone(), saved.clone());
        relm4::spawn_local(async move {
            let text = match send(group, typed, &saved).await {
                Ok(()) => gettext("Changes saved"),
                Err(error) => {
                    save.set_sensitive(true);
                    error.to_string()
                }
            };
            let toast = adw::Toast::builder().title(text).use_markup(false).build();
            toasts.add_toast(toast);
        });
    });

    Some(
        adw::NavigationPage::builder()
            .title(gettext("Permissions"))
            .child(&view)
            .build(),
    )
}

fn is_public(store: &SharedStore, group: Group) -> bool {
    let store = store.borrow();
    store
        .chats
        .get(&group.chat_id)
        .and_then(|chat| store.usernames(chat))
        .is_some_and(|names| !names.active_usernames.is_empty())
}

/// Sends what changed. What was accepted before an error isn't sent again.
async fn send(group: Group, typed: Saved, saved: &RefCell<Saved>) -> Result<(), TdError> {
    let permissions = typed.permissions;
    if permissions != saved.borrow().permissions {
        let request =
            functions::set_chat_permissions(group.chat_id, permissions.clone(), client_id());
        call(request).await?;
        saved.borrow_mut().permissions = permissions;
    }
    if typed.delay != saved.borrow().delay {
        let request = functions::set_chat_slow_mode_delay(group.chat_id, typed.delay, client_id());
        call(request).await?;
        saved.borrow_mut().delay = typed.delay;
    }
    if typed.is_history_visible != saved.borrow().is_history_visible {
        let request = functions::toggle_supergroup_is_all_history_available(
            group.id,
            typed.is_history_visible,
            client_id(),
        );
        call(request).await?;
        saved.borrow_mut().is_history_visible = typed.is_history_visible;
    }
    Ok(())
}

fn delay_label(seconds: i32) -> String {
    match seconds {
        0 => gettext("Off"),
        3600 => gettext("1 hour"),
        seconds if seconds < 60 => gettext("{count} sec").replace("{count}", &seconds.to_string()),
        seconds => gettext("{count} min").replace("{count}", &(seconds / 60).to_string()),
    }
}
