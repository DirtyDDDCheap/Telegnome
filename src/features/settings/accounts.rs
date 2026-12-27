//! The other accounts, and room for one more.

use std::path::PathBuf;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gdk;
use relm4::{adw, gtk};

use super::{RowGroup, section_icon};
use crate::components::badge::Badge;
use crate::components::chat_tile::avatar_text;
use crate::libs::textures;

/// How many accounts the app takes, like Telegram's own.
pub const LIMIT: usize = 4;

const AVATAR_SIZE: i32 = 32;
/// Sharp on a screen that shows two pixels for one.
const DECODE_SIZE: (i32, i32) = (2 * AVATAR_SIZE, 2 * AVATAR_SIZE);

#[derive(Clone, Debug, PartialEq)]
pub struct AccountRow {
    pub name: String,
    pub photo: Option<PathBuf>,
    pub unread: i32,
    pub is_shown: bool,
}

pub struct Accounts {
    group: RowGroup,
    rows: Vec<AccountRow>,
}

impl Accounts {
    pub fn new() -> Self {
        let accounts = Self {
            group: RowGroup::new(""),
            rows: Vec::new(),
        };
        accounts.group.replace(vec![add_row().upcast()]);
        accounts
    }

    pub fn widget(&self) -> &adw::PreferencesGroup {
        self.group.widget()
    }

    pub fn show(&mut self, rows: Vec<AccountRow>) {
        if rows == self.rows {
            return;
        }
        let mut widgets: Vec<gtk::Widget> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.is_shown)
            .map(|(position, row)| account_row(position as u32, row).upcast())
            .collect();
        if rows.len() < LIMIT {
            widgets.push(add_row().upcast());
        }
        self.group.replace(widgets);
        self.rows = rows;
    }
}

fn account_row(position: u32, account: &AccountRow) -> adw::ActionRow {
    let name = if account.name.is_empty() {
        gettext("Not logged in")
    } else {
        account.name.clone()
    };
    let row = adw::ActionRow::builder()
        .title(&name)
        .use_markup(false)
        .activatable(true)
        .action_name("win.account")
        .action_target(&position.to_variant())
        .build();
    let avatar = adw::Avatar::new(AVATAR_SIZE, Some(&avatar_text(&name)), true);
    if let Some(path) = account.photo.clone() {
        let shown = avatar.clone();
        relm4::spawn_local(async move {
            let path = path.to_string_lossy().into_owned();
            if let Some(texture) = textures::decode_file(path, DECODE_SIZE).await {
                shown.set_custom_image(Some(texture.upcast_ref::<gdk::Paintable>()));
            }
        });
    }
    row.add_prefix(&avatar);
    let unread = Badge::default();
    unread.set_valign(gtk::Align::Center);
    unread.set_count(account.unread);
    row.add_suffix(&unread);
    row
}

fn add_row() -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(gettext("Add Account"))
        .activatable(true)
        .action_name("win.add-account")
        .build();
    row.add_prefix(&section_icon("ggram-person-add-symbolic"));
    row
}
