//! Sets that aren't in the panel: the trending and the archived ones.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{StickerSets, StickerType, TrendingStickerSets};
use tdlib_rs::functions;
use tdlib_rs::types::StickerSetInfo;

use super::super::{SettingsMsg, toast_error};
use super::row::row;
use crate::components::widgets::icon_button;
use crate::libs::tdlib::{TdError, call, client_id, fire};

const PAGE: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Trending,
    Archived,
}

#[derive(Clone)]
pub struct Others {
    page: adw::PreferencesPage,
    group: adw::PreferencesGroup,
    empty: adw::StatusPage,
    more: adw::ButtonRow,
    kind: Kind,
    sticker_type: StickerType,
    toast: Sender<SettingsMsg>,
    shown: Rc<RefCell<Vec<i64>>>,
    /// How many Telegram has gone through, with those that aren't shown.
    loaded: Rc<Cell<i32>>,
}

/// How many trending sets the user hasn't seen yet.
pub async fn unseen_count() -> usize {
    match trending(StickerType::Regular, 0).await {
        Ok((sets, _)) => sets.iter().filter(|set| !set.is_viewed).count(),
        Err(_) => 0,
    }
}

async fn trending(kind: StickerType, offset: i32) -> Result<(Vec<StickerSetInfo>, i32), TdError> {
    let request = functions::get_trending_sticker_sets(kind, offset, PAGE, client_id());
    let TrendingStickerSets::TrendingStickerSets(found) = call(request).await?;
    Ok((found.sets, found.total_count))
}

async fn archived(kind: StickerType, last: i64) -> Result<(Vec<StickerSetInfo>, i32), TdError> {
    let request = functions::get_archived_sticker_sets(kind, last, PAGE, client_id());
    let StickerSets::StickerSets(found) = call(request).await?;
    Ok((found.sets, found.total_count))
}

impl Others {
    pub fn new(kind: Kind, sticker_type: StickerType, toast: &Sender<SettingsMsg>) -> Self {
        let this = Self {
            page: adw::PreferencesPage::new(),
            group: adw::PreferencesGroup::builder().visible(false).build(),
            empty: adw::StatusPage::builder()
                .icon_name("ggram-emoji-symbolic")
                .title(gettext("Nothing Here Yet"))
                .css_classes(["compact"])
                .visible(false)
                .build(),
            more: adw::ButtonRow::builder()
                .title(gettext("Show More"))
                .build(),
            kind,
            sticker_type,
            toast: toast.clone(),
            shown: Rc::default(),
            loaded: Rc::default(),
        };
        if kind == Kind::Archived {
            this.group.set_description(Some(&gettext(
                "You can have up to 200 sets installed. Unused sets are archived when you add more.",
            )));
            this.empty
                .set_description(Some(&gettext("Your archived sets will appear here")));
        }
        let status = adw::PreferencesGroup::new();
        status.add(&this.empty);
        let end = adw::PreferencesGroup::new();
        end.add(&this.more);
        this.more.set_visible(false);
        this.page.add(&this.group);
        this.page.add(&end);
        this.page.add(&status);
        let next = this.clone();
        this.more.connect_activated(move |_| next.load());
        this.load();
        this
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }

    fn load(&self) {
        self.more.set_sensitive(false);
        let this = self.clone();
        relm4::spawn_local(async move {
            let kind = this.sticker_type.clone();
            let last = this.shown.borrow().last().copied().unwrap_or_default();
            let found = match this.kind {
                Kind::Trending => trending(kind, this.loaded.get()).await,
                Kind::Archived => archived(kind, last).await,
            };
            this.more.set_sensitive(true);
            match found {
                Ok((sets, total)) => this.add(&sets, total),
                Err(error) => toast_error(&this.toast, &error),
            }
        });
    }

    fn add(&self, sets: &[StickerSetInfo], total: i32) {
        self.loaded.set(self.loaded.get() + sets.len() as i32);
        for set in sets {
            if self.shown.borrow().contains(&set.id) {
                continue;
            }
            self.shown.borrow_mut().push(set.id);
            self.group.add(&self.row(set));
        }
        let is_empty = self.shown.borrow().is_empty();
        self.group.set_visible(!is_empty);
        self.empty.set_visible(is_empty);
        self.more
            .set_visible(!sets.is_empty() && self.loaded.get() < total);
        if self.kind == Kind::Trending {
            let unseen: Vec<i64> = sets
                .iter()
                .filter(|set| !set.is_viewed)
                .map(|set| set.id)
                .collect();
            if !unseen.is_empty() {
                fire(functions::view_trending_sticker_sets(unseen, client_id()));
            }
        }
    }

    fn row(&self, set: &StickerSetInfo) -> adw::ActionRow {
        let row = row(set, &self.toast);
        let add = gtk::Button::builder().valign(gtk::Align::Center).build();
        let is_installed = Rc::new(Cell::new(set.is_installed && !set.is_archived));
        show_state(&add, is_installed.get());
        let (this, set_id, known) = (self.clone(), set.id, is_installed.clone());
        add.connect_clicked(move |button| {
            let is_wanted = !known.get();
            let (button, known) = (button.clone(), known.clone());
            this.change(set_id, is_wanted, move || {
                known.set(is_wanted);
                show_state(&button, is_wanted);
            });
        });
        row.add_suffix(&add);
        if self.kind == Kind::Archived {
            let delete = icon_button("ggram-delete-symbolic", &gettext("Delete"));
            delete.add_css_class("flat");
            delete.set_valign(gtk::Align::Center);
            let (this, weak) = (self.clone(), row.downgrade());
            delete.connect_clicked(move |_| {
                let (group, weak) = (this.group.clone(), weak.clone());
                this.change(set_id, false, move || {
                    if let Some(row) = weak.upgrade() {
                        group.remove(&row);
                    }
                });
            });
            row.add_suffix(&delete);
        }
        row
    }

    fn change(&self, set_id: i64, is_installed: bool, on_done: impl FnOnce() + 'static) {
        let toast = self.toast.clone();
        relm4::spawn_local(async move {
            let request = functions::change_sticker_set(set_id, is_installed, false, client_id());
            match call(request).await {
                Ok(()) => on_done(),
                Err(error) => toast_error(&toast, &error),
            }
        });
    }
}

fn show_state(button: &gtk::Button, is_installed: bool) {
    button.set_label(&if is_installed {
        gettext("Added")
    } else {
        gettext("Add")
    });
    if is_installed {
        button.add_css_class("flat");
    } else {
        button.remove_css_class("flat");
    }
}
