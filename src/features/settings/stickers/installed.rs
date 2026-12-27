//! The user's sets, in the order of the panel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{StickerSets, StickerType};
use tdlib_rs::functions;
use tdlib_rs::types::StickerSetInfo;

use super::super::{RowGroup, SettingsMsg, toast_error};
use super::row::row;
use crate::components::movable::{self, To};
use crate::components::widgets::icon_button;
use crate::libs::tdlib::{call, client_id};

#[derive(Clone)]
pub struct Installed {
    rows: RowGroup,
    kind: StickerType,
    toast: Sender<SettingsMsg>,
    sets: Rc<RefCell<Vec<StickerSetInfo>>>,
    /// A row moved with the keyboard, focused again once the list has the new order.
    focused: Rc<Cell<Option<i64>>>,
}

impl Installed {
    pub fn new(kind: StickerType, toast: &Sender<SettingsMsg>) -> Self {
        let title = if kind == StickerType::CustomEmoji {
            gettext("Emoji Sets")
        } else {
            gettext("Sticker Sets")
        };
        let rows = RowGroup::new(&title);
        rows.widget().set_description(Some(&gettext(
            "Drag the sets to change their order, or press Alt with an arrow key.",
        )));
        rows.widget().set_visible(false);
        Self {
            rows,
            kind,
            toast: toast.clone(),
            sets: Rc::default(),
            focused: Rc::default(),
        }
    }

    pub fn widget(&self) -> &adw::PreferencesGroup {
        self.rows.widget()
    }

    pub fn load(&self) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_installed_sticker_sets(this.kind.clone(), client_id());
            match call(request).await {
                Ok(StickerSets::StickerSets(found)) => {
                    if *this.sets.borrow() != found.sets || this.focused.get().is_some() {
                        this.show(found.sets);
                    }
                }
                Err(error) => toast_error(&this.toast, &error),
            }
        });
    }

    fn show(&self, sets: Vec<StickerSetInfo>) {
        let mut focused = None;
        let rows = sets.iter().map(|set| {
            let row = self.row(set);
            if self.focused.get() == Some(set.id) {
                focused = Some(row.clone());
            }
            row.upcast()
        });
        self.rows.replace(rows.collect());
        self.rows.widget().set_visible(!sets.is_empty());
        self.sets.replace(sets);
        if let Some(row) = focused {
            row.grab_focus();
            self.focused.set(None);
        }
    }

    fn row(&self, set: &StickerSetInfo) -> adw::ActionRow {
        let row = row(set, &self.toast);
        row.add_prefix(&movable::handle());
        let this = self.clone();
        movable::install(&row, set.id, move |id, to| this.move_set(id, to));

        let remove = icon_button("ggram-delete-symbolic", &gettext("Remove"));
        remove.add_css_class("flat");
        remove.set_valign(gtk::Align::Center);
        let (this, set_id, title) = (self.clone(), set.id, set.title.clone());
        remove.connect_clicked(move |button| this.ask_remove(button, set_id, &title));
        row.add_suffix(&remove);
        row
    }

    fn move_set(&self, id: i64, to: To) {
        let mut sets = self.sets.borrow().clone();
        let ids: Vec<i64> = sets.iter().map(|set| set.id).collect();
        let Some(moved) = movable::moved(&ids, id, to) else {
            return;
        };
        if matches!(to, To::Step(_)) {
            self.focused.set(Some(id));
        }
        sets.sort_by_key(|set| moved.iter().position(|id| *id == set.id));
        self.show(sets);
        let this = self.clone();
        relm4::spawn_local(async move {
            let kind = this.kind.clone();
            let request = functions::reorder_installed_sticker_sets(kind, moved, client_id());
            if let Err(error) = call(request).await {
                toast_error(&this.toast, &error);
                this.load();
            }
        });
    }

    fn ask_remove(&self, button: &gtk::Button, set_id: i64, title: &str) {
        let body = gettext("An archived set can be brought back from the archived ones.");
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Remove “{name}”?").replace("{name}", title)),
            Some(&body),
        );
        dialog.add_responses(&[
            ("cancel", &gettext("_Cancel")),
            ("archive", &gettext("_Archive")),
            ("delete", &gettext("_Delete")),
        ]);
        dialog.set_response_appearance("archive", adw::ResponseAppearance::Suggested);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_close_response("cancel");
        let this = self.clone();
        dialog.connect_response(None, move |_, response| match response {
            "archive" => this.change(set_id, true),
            "delete" => this.change(set_id, false),
            _ => {}
        });
        dialog.present(Some(button));
    }

    fn change(&self, set_id: i64, is_archived: bool) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::change_sticker_set(set_id, false, is_archived, client_id());
            if let Err(error) = call(request).await {
                toast_error(&this.toast, &error);
            }
            this.load();
        });
    }
}
