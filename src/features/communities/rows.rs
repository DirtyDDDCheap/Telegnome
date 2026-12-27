//! Rows that several pages about a community share.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;

use super::frame::Frame;
use crate::components::chat_tile::bind_avatar;
use crate::components::widgets::hint;
use crate::features::members;

const AVATAR: i32 = 40;

/// A chat or person with its picture.
pub fn chat_row(frame: &Frame, id: i64, about: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title_lines(1)
        .subtitle_lines(2)
        .subtitle(about)
        .build();
    let avatar = adw::Avatar::builder()
        .size(AVATAR)
        .show_initials(true)
        .build();
    if let Some(tile) = members::tile(&frame.store, id) {
        row.set_title(&tile.title);
        bind_avatar(
            &avatar,
            &Rc::default(),
            &tile.title,
            tile.photo.as_ref(),
            tile.special,
        );
    }
    row.add_prefix(&avatar);
    row
}

/// Two choices, one of which is on.
pub struct Choice {
    pub group: adw::PreferencesGroup,
    first: gtk::CheckButton,
}

impl Choice {
    pub fn new(title: &str, options: [(String, String); 2], is_first: bool) -> Self {
        let group = adw::PreferencesGroup::builder().title(title).build();
        let [first, second] = options.map(|(title, about)| {
            let check = gtk::CheckButton::builder()
                .valign(gtk::Align::Center)
                .build();
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(about)
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            group.add(&row);
            check
        });
        second.set_group(Some(&first));
        first.set_active(is_first);
        second.set_active(!is_first);
        Self { group, first }
    }

    pub fn is_first(&self) -> bool {
        self.first.is_active()
    }

    pub fn connect_changed(&self, on_change: impl Fn(bool) + 'static) {
        self.first
            .connect_toggled(move |first| on_change(first.is_active()));
    }
}

/// Who sees a chat that is added to a community.
pub fn visibility() -> Choice {
    let choice = Choice::new(
        &gettext("Chat Visibility"),
        [
            (
                gettext("Visible"),
                gettext("Anyone in the community will be able to see this chat."),
            ),
            (
                gettext("Hidden"),
                gettext("Only invited members and community admins will see this chat."),
            ),
        ],
        true,
    );
    choice
        .group
        .add(&hint(&gettext("You won't be able to change this later.")));
    choice
}

pub fn main_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["suggested-action"])
        .build()
}

/// Leads to another page and shows how much there is.
pub fn page_row(title: &str, icon: &str, count: i32, open: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    if count > 0 {
        let count = gtk::Label::builder()
            .label(count.to_string())
            .css_classes(["dim-label", "numeric"])
            .build();
        row.add_suffix(&count);
    }
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.connect_activated(move |_| open());
    row
}

/// A page whose rows Telegram has to be asked for.
pub struct Listing {
    pub root: gtk::Stack,
    pub page: adw::PreferencesPage,
}

impl Listing {
    pub fn new(icon: &str, empty: &str) -> Self {
        let page = adw::PreferencesPage::new();
        let empty = adw::StatusPage::builder()
            .icon_name(icon)
            .title(empty)
            .build();
        let root = gtk::Stack::new();
        root.add_named(&adw::Spinner::new(), Some("loading"));
        root.add_named(&page, Some("list"));
        root.add_named(&empty, Some("empty"));
        Self { root, page }
    }

    pub fn show(&self, is_empty: bool) {
        let name = if is_empty { "empty" } else { "list" };
        self.root.set_visible_child_name(name);
    }
}
