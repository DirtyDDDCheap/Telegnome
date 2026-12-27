//! Rows for a link and for a person.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::InputMessageContent;
use tdlib_rs::functions;
use tdlib_rs::types::{ChatInviteLink, FormattedText, InputMessageText};

use super::{details, now, qr_dialog, status_of, title_of};
use crate::components::avatar;
use crate::components::widgets::{MenuEntry, confirm, fill_menu, icon_button, popup_menu};
use crate::features::forward;
use crate::features::members::{self, Frame};
use crate::libs::tdlib::{call, client_id};

const AVATAR: i32 = 40;

pub(super) enum Change {
    Edit(ChatInviteLink),
    Revoke(String),
    Delete(String),
    DeleteAll,
}

pub(super) fn copy(widget: &impl IsA<gtk::Widget>, link: &str) {
    widget.clipboard().set_text(link);
}

/// A click opens the link's page. The menu holds what can be done with it.
pub(super) fn link_row(
    frame: &Frame,
    link: &ChatInviteLink,
    on_change: impl Fn(Change) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(title_of(link))
        .title_lines(1)
        .subtitle(status_of(link, now()))
        .activatable(true)
        .build();
    let (opened, shown) = (frame.clone(), link.clone());
    row.connect_activated(move |_| details::open(&opened, &shown));

    if !link.is_revoked {
        let button = icon_button("ggram-copy-symbolic", &gettext("Copy Link"));
        let (frame, url) = (frame.clone(), link.invite_link.clone());
        button.connect_clicked(move |button| {
            copy(button, &url);
            frame.toast(&gettext("Link copied"));
        });
        row.add_suffix(&button);
    }

    row.insert_action_group("invite", Some(&actions(frame, link, on_change)));
    let menu = gio::Menu::new();
    fill_menu(&menu, &entries(link));
    crate::components::widgets::add_context_menu(&row, &menu);
    let more = icon_button("ggram-more-symbolic", &gettext("More"));
    more.connect_clicked(move |more| {
        let (x, y) = (0.0, f64::from(more.height()));
        popup_menu(Some(more.upcast_ref()), &menu, x, y, &|_| {});
    });
    row.add_suffix(&more);
    row
}

fn entries(link: &ChatInviteLink) -> Vec<MenuEntry> {
    let entry = |label: String, action| MenuEntry {
        label,
        action,
        target: None,
    };
    if link.is_revoked {
        return vec![entry(gettext("Delete"), "invite.delete")];
    }
    let mut entries = vec![
        entry(gettext("Copy Link"), "invite.copy"),
        entry(gettext("Share Link"), "invite.share"),
        entry(gettext("Get QR Code"), "invite.qr"),
    ];
    if !link.is_primary {
        entries.push(entry(gettext("Edit Link"), "invite.edit"));
    }
    entries.push(entry(gettext("Revoke Link"), "invite.revoke.delete"));
    entries
}

fn actions(
    frame: &Frame,
    link: &ChatInviteLink,
    on_change: impl Fn(Change) + 'static,
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, run: Box<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| run());
        group.add_action(&action);
    };
    let on_change = Rc::new(on_change);
    let url = link.invite_link.clone();

    let (shown, text) = (frame.clone(), url.clone());
    add(
        "copy",
        Box::new(move || {
            if let Some(navigation) = shown.navigation() {
                copy(&navigation, &text);
                shown.toast(&gettext("Link copied"));
            }
        }),
    );
    let (shown, text) = (frame.clone(), url.clone());
    add("share", Box::new(move || share(&shown, &text)));
    let (shown, text) = (frame.clone(), url.clone());
    add("qr", Box::new(move || qr_dialog::present(&shown, &text)));
    let (change, edited) = (on_change.clone(), link.clone());
    add(
        "edit",
        Box::new(move || change(Change::Edit(edited.clone()))),
    );
    let (shown, change, text) = (frame.clone(), on_change.clone(), url.clone());
    add(
        "revoke.delete",
        Box::new(move || {
            let Some(navigation) = shown.navigation() else {
                return;
            };
            let body = if shown.group.is_channel {
                gettext(
                    "Are you sure you want to revoke this link? Once you do, no one will be able to join the channel using it.",
                )
            } else {
                gettext(
                    "Are you sure you want to revoke this link? Once the link is revoked, no one will be able to join using it.",
                )
            };
            let (change, text) = (change.clone(), text.clone());
            confirm(
                &navigation,
                &gettext("Revoke Link?"),
                &body,
                &gettext("_Revoke"),
                move || change(Change::Revoke(text.clone())),
            );
        }),
    );
    add(
        "delete",
        Box::new(move || on_change(Change::Delete(url.clone()))),
    );
    group
}

/// Sends the link to a chat that the user picks.
pub(super) fn share(frame: &Frame, link: &str) {
    let Some(navigation) = frame.navigation() else {
        return;
    };
    let (shown, link) = (frame.clone(), link.to_owned());
    let title = gettext("Share Link");
    forward::present(&navigation, &frame.store.borrow(), &title, move |chat_id| {
        let content = InputMessageContent::InputMessageText(InputMessageText {
            text: FormattedText {
                text: link.clone(),
                entities: Vec::new(),
            },
            link_preview_options: None,
            clear_draft: false,
        });
        let frame = shown.clone();
        relm4::spawn_local(async move {
            let request = functions::send_message(chat_id, None, None, None, content, client_id());
            frame.toast(&match call(request).await {
                Ok(_) => gettext("Link sent"),
                Err(error) => error.to_string(),
            });
        });
    });
}

pub(super) fn person_row(frame: &Frame, user_id: i64, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(frame.name_of(user_id))
        .title_lines(1)
        .subtitle(subtitle)
        .build();
    if let Some(tile) = members::tile(&frame.store, user_id) {
        let face = adw::Avatar::builder()
            .size(AVATAR)
            .show_initials(true)
            .text(&tile.title)
            .build();
        avatar::bind(&face, &Rc::default(), tile.photo.as_ref());
        row.add_prefix(&face);
    }
    row
}

/// Adds a row that asks for the next page and goes away when it is pressed.
pub(super) fn add_more_row(group: &adw::PreferencesGroup, on_press: impl Fn() + 'static) {
    let more = adw::ButtonRow::builder()
        .title(gettext("Show More"))
        .build();
    let weak: glib::WeakRef<adw::PreferencesGroup> = group.downgrade();
    more.connect_activated(move |row| {
        if let Some(group) = weak.upgrade() {
            group.remove(row);
        }
        on_press();
    });
    group.add(&more);
}
