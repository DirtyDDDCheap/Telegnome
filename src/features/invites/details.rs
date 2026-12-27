//! The page of one link: its creator and the people who joined through it.

use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::ChatInviteLinkMembers;
use tdlib_rs::functions;
use tdlib_rs::types::{ChatInviteLink, ChatInviteLinkMember};

use super::row::{add_more_row, copy, person_row, share};
use super::{now, qr_dialog, requests, status_of};
use crate::features::members::Frame;
use crate::libs::format;
use crate::libs::tdlib::{call, client_id};

const PAGE_SIZE: i32 = 50;

pub(super) fn open(frame: &Frame, link: &ChatInviteLink) {
    let content = adw::PreferencesPage::new();
    content.add(&address_group(frame, link));
    if link.pending_join_request_count > 0 {
        content.add(&requests_group(frame, link));
    }
    let creator = adw::PreferencesGroup::builder()
        .title(gettext("Link Created By"))
        .build();
    content.add(&creator);
    let joined = adw::PreferencesGroup::builder()
        .title(
            ngettext(
                "{count} person joined",
                "{count} people joined",
                u32::try_from(link.member_count).unwrap_or_default(),
            )
            .replace("{count}", &link.member_count.to_string()),
        )
        .visible(link.member_count > 0)
        .build();
    content.add(&joined);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    let title = if link.name.is_empty() {
        gettext("Invite Link")
    } else {
        link.name.clone()
    };
    frame.push(&adw::NavigationPage::new(&view, &title));

    let (shown, made) = (frame.clone(), (link.creator_user_id, link.date));
    relm4::spawn_local(async move {
        let (creator_id, date) = made;
        shown.know(creator_id).await;
        creator.add(&clickable(&shown, creator_id, &day_and_time(date)));
    });
    if link.member_count > 0 {
        let people = Rc::new(People {
            frame: frame.clone(),
            link: link.invite_link.clone(),
        });
        people.load(joined, None);
    }
}

fn address_group(frame: &Frame, link: &ChatInviteLink) -> adw::PreferencesGroup {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(link.invite_link.trim_start_matches("https://"))
        .title_selectable(true)
        .subtitle(status_of(link, now()))
        .build();
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    if link.is_revoked {
        return group;
    }

    let buttons = gtk::Box::builder()
        .spacing(8)
        .homogeneous(true)
        .margin_top(12)
        .build();
    let button = |icon: &str, label: String| {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        content.append(&gtk::Image::from_icon_name(icon));
        let label = gtk::Label::builder()
            .label(label)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        content.append(&label);
        gtk::Button::builder()
            .child(&content)
            .css_classes(["stacked-action"])
            .build()
    };
    let copies = button("ggram-copy-symbolic", gettext("Copy"));
    let (shown, url) = (frame.clone(), link.invite_link.clone());
    copies.connect_clicked(move |button| {
        copy(button, &url);
        shown.toast(&gettext("Link copied"));
    });
    let shares = button("ggram-forward-symbolic", gettext("Share"));
    let (shown, url) = (frame.clone(), link.invite_link.clone());
    shares.connect_clicked(move |_| share(&shown, &url));
    let code = button("ggram-qr-symbolic", gettext("QR Code"));
    let (shown, url) = (frame.clone(), link.invite_link.clone());
    code.connect_clicked(move |_| qr_dialog::present(&shown, &url));
    for button in [&copies, &shares, &code] {
        buttons.append(button);
    }
    group.add(&buttons);
    group
}

fn requests_group(frame: &Frame, link: &ChatInviteLink) -> adw::PreferencesGroup {
    let row = adw::ActionRow::builder()
        .title(gettext("Join Requests"))
        .activatable(true)
        .build();
    row.add_suffix(
        &gtk::Label::builder()
            .label(link.pending_join_request_count.to_string())
            .css_classes(["dim-label", "numeric"])
            .build(),
    );
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let (frame, url) = (frame.clone(), link.invite_link.clone());
    row.connect_activated(move |_| requests::open(&frame, &url));
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    group
}

fn clickable(frame: &Frame, user_id: i64, subtitle: &str) -> adw::ActionRow {
    let row = person_row(frame, user_id, subtitle);
    row.set_activatable(true);
    let frame = frame.clone();
    row.connect_activated(move |_| frame.open_person(user_id));
    row
}

fn day_and_time(date: i32) -> String {
    format!(
        "{}, {}",
        format::format_day(date),
        format::format_time(date)
    )
}

struct People {
    frame: Frame,
    link: String,
}

impl People {
    fn load(self: Rc<Self>, group: adw::PreferencesGroup, after: Option<ChatInviteLinkMember>) {
        relm4::spawn_local(async move {
            let request = functions::get_chat_invite_link_members(
                self.frame.group.chat_id,
                self.link.clone(),
                false,
                after,
                PAGE_SIZE,
                client_id(),
            );
            let members = match call(request).await {
                Ok(ChatInviteLinkMembers::ChatInviteLinkMembers(found)) => found.members,
                Err(error) => return self.frame.toast(&error.to_string()),
            };
            for member in &members {
                self.frame.know(member.user_id).await;
                let how = if member.via_chat_folder_invite_link {
                    gettext("joined via folder invite link")
                } else {
                    day_and_time(member.joined_chat_date)
                };
                group.add(&clickable(&self.frame, member.user_id, &how));
            }
            if members.len() == PAGE_SIZE as usize {
                let (last, weak) = (members.last().cloned(), group.downgrade());
                add_more_row(&group, move || {
                    if let Some(group) = weak.upgrade() {
                        self.clone().load(group, last.clone());
                    }
                });
            }
        });
    }
}
