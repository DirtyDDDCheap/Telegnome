use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::accessible::Property;
use relm4::gtk::{gdk, glib};
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::RecommendedChatFolders;
use tdlib_rs::functions;
use tdlib_rs::types::{ChatFolderInfo, RecommendedChatFolder};

use super::{RowGroup, SettingsMsg, toast_error};
use crate::features::folder_editor;
use crate::libs::tdlib::{self, call, option_bool};
use crate::modules::store::SharedStore;

/// Lists the chat folders in the order of their tabs, and the ones Telegram suggests.
#[derive(Clone)]
pub struct Folders {
    page: adw::PreferencesPage,
    rows: RowGroup,
    recommended: RowGroup,
    store: SharedStore,
    toast: Sender<SettingsMsg>,
    shown: Rc<RefCell<Shown>>,
    /// Only Premium users may move "All Chats" from the first place.
    is_premium: Rc<Cell<bool>>,
    /// A row moved with the keyboard, focused again once the list has the new order.
    focused: Rc<Cell<Option<Entry>>>,
}

#[derive(Default, PartialEq)]
struct Shown {
    folders: Vec<ChatFolderInfo>,
    main_position: i32,
}

/// A folder by its id; `None` is "All Chats".
type Entry = Option<i32>;

impl Folders {
    pub fn new(store: SharedStore, toast: Sender<SettingsMsg>) -> Self {
        let this = Self {
            page: adw::PreferencesPage::new(),
            rows: RowGroup::new(""),
            recommended: RowGroup::new(&gettext("Recommended")),
            store,
            toast,
            shown: Rc::default(),
            is_premium: Rc::default(),
            focused: Rc::default(),
        };
        this.rows.widget().set_description(Some(&gettext(
            "Create folders for different groups of chats and quickly switch between them. Drag the folders to change their order, or press Alt with an arrow key.",
        )));
        this.recommended.widget().set_visible(false);
        this.page.add(this.rows.widget());
        this.page.add(this.recommended.widget());
        this
    }

    pub fn page(&self) -> &adw::PreferencesPage {
        &self.page
    }

    pub fn load(&self) {
        self.show();
        let this = self.clone();
        relm4::spawn_local(async move {
            let is_premium = option_bool("is_premium").await.unwrap_or_default();
            if this.is_premium.replace(is_premium) != is_premium {
                this.show();
            }
        });
        self.load_recommended();
    }

    /// Follows the store, which also reports every change of an unread count.
    pub fn rebuild(&self) {
        let is_same = {
            let store = self.store.borrow();
            let shown = self.shown.borrow();
            shown.folders == store.chat_folders
                && shown.main_position == store.main_chat_list_position
        };
        if !is_same {
            self.show();
            self.load_recommended();
        }
    }

    fn show(&self) {
        let shown = {
            let store = self.store.borrow();
            Shown {
                folders: store.chat_folders.clone(),
                main_position: store.main_chat_list_position,
            }
        };
        let entries = entries(&shown);
        let mut rows: Vec<gtk::Widget> = Vec::new();
        let mut focused = None;
        for &entry in &entries {
            let folder = shown.folders.iter().find(|folder| Some(folder.id) == entry);
            let row = self.folder_row(folder);
            if self.focused.get() == Some(entry) {
                focused = Some(row.clone());
            }
            rows.push(row.upcast());
        }

        let create = adw::ButtonRow::builder()
            .title(gettext("Create Folder"))
            .start_icon_name("list-add-symbolic")
            .build();
        let store = self.store.clone();
        create.connect_activated(move |row| folder_editor::create(row, &store, Vec::new()));
        rows.push(create.upcast());

        self.rows.replace(rows);
        self.shown.replace(shown);
        if let Some(row) = focused {
            row.grab_focus();
            self.focused.set(None);
        }
    }

    fn folder_row(&self, folder: Option<&ChatFolderInfo>) -> adw::ActionRow {
        let entry = folder.map(|folder| folder.id);
        let title = match folder {
            Some(folder) => folder.name.text.text.clone(),
            None => gettext("All Chats"),
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .activatable(entry.is_some())
            .build();
        let handle = gtk::Image::from_icon_name("ggram-drag-symbolic");
        handle.add_css_class("dim-label");
        if entry.is_none() && !self.is_premium.get() {
            handle.set_opacity(0.0);
        }
        row.add_prefix(&handle);
        self.make_movable(&row, entry);

        let Some(folder_id) = entry else {
            row.set_focusable(true);
            return row;
        };
        let this = self.clone();
        row.connect_activated(move |row| {
            let toast = this.toast.clone();
            folder_editor::edit(row, &this.store, folder_id, move |error| {
                toast.emit(SettingsMsg::Toast(error));
            });
        });

        let label = gettext("Delete Folder");
        let delete = gtk::Button::builder()
            .icon_name("ggram-delete-symbolic")
            .tooltip_text(&label)
            .valign(gtk::Align::Center)
            .build();
        delete.add_css_class("flat");
        delete.update_property(&[Property::Label(&label)]);
        let toast = self.toast.clone();
        delete.connect_clicked(move |button| {
            let toast = toast.clone();
            folder_editor::ask_delete(button, folder_id, move |result| {
                if let Err(error) = result {
                    toast_error(&toast, &error);
                }
            });
        });
        row.add_suffix(&delete);
        row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
        row
    }

    fn make_movable(&self, row: &adw::ActionRow, entry: Entry) {
        // "All Chats" travels as 0, which no folder has.
        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .content(&gdk::ContentProvider::for_value(
                &entry.unwrap_or_default().to_value(),
            ))
            .build();
        let dragged = row.downgrade();
        drag.connect_drag_begin(move |drag, _| {
            if let Some(row) = dragged.upgrade() {
                drag.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
            }
        });
        row.add_controller(drag);

        let drop = gtk::DropTarget::new(glib::Type::I32, gdk::DragAction::MOVE);
        let this = self.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(dragged) = value.get::<i32>() else {
                return false;
            };
            this.move_to(Some(dragged).filter(|id| *id != 0), |order| {
                order.iter().position(|other| *other == entry)
            })
        });
        row.add_controller(drop);

        let keys = gtk::EventControllerKey::new();
        let this = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let step = match key {
                gdk::Key::Up => -1,
                gdk::Key::Down => 1,
                _ => return glib::Propagation::Proceed,
            };
            if !modifiers.contains(gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            let is_moved = this.move_to(entry, |order| {
                let from = order.iter().position(|other| *other == entry)?;
                from.checked_add_signed(step)
            });
            if is_moved {
                this.focused.set(Some(entry));
            }
            glib::Propagation::Stop
        });
        row.add_controller(keys);
    }

    /// Sends the new order, if it is one. The rows follow once TDLib reports it.
    fn move_to(&self, entry: Entry, target: impl Fn(&[Entry]) -> Option<usize>) -> bool {
        let order = entries(&self.shown.borrow());
        let Some(to) = target(&order) else {
            return false;
        };
        let moved = moved(&order, entry, to, self.is_premium.get());
        if moved == order {
            return false;
        }

        let main_position = moved.iter().position(Option::is_none).unwrap_or_default();
        let folder_ids = moved.into_iter().flatten().collect();
        let toast = self.toast.clone();
        relm4::spawn_local(async move {
            let request = functions::reorder_chat_folders(
                folder_ids,
                main_position as i32,
                tdlib::client_id(),
            );
            if let Err(error) = call(request).await {
                toast_error(&toast, &error);
            }
        });
        true
    }

    fn load_recommended(&self) {
        let this = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_recommended_chat_folders(tdlib::client_id());
            // Suggestions aren't worth an error message.
            let folders = match call(request).await {
                Ok(RecommendedChatFolders::RecommendedChatFolders(found)) => found.chat_folders,
                Err(_) => Vec::new(),
            };
            let rows = folders.into_iter();
            let rows: Vec<_> = rows.map(|folder| this.recommended_row(folder)).collect();
            this.recommended.widget().set_visible(!rows.is_empty());
            this.recommended.replace(rows);
        });
    }

    fn recommended_row(&self, recommended: RecommendedChatFolder) -> gtk::Widget {
        let add = gtk::Button::builder()
            .label(gettext("Add"))
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&recommended.folder.name.text.text)
            .subtitle(&recommended.description)
            .build();
        row.add_suffix(&add);
        let toast = self.toast.clone();
        add.connect_clicked(move |add| {
            add.set_sensitive(false);
            let (add, toast) = (add.clone(), toast.clone());
            let folder = recommended.folder.clone();
            relm4::spawn_local(async move {
                if let Err(error) = folder_editor::create_folder(folder).await {
                    toast_error(&toast, &error);
                    add.set_sensitive(true);
                }
            });
        });
        row.upcast()
    }
}

/// The tabs in their order.
fn entries(shown: &Shown) -> Vec<Entry> {
    let mut entries: Vec<Entry> = shown.folders.iter().map(|folder| Some(folder.id)).collect();
    if !entries.is_empty() {
        let position = usize::try_from(shown.main_position).unwrap_or_default();
        entries.insert(position.min(entries.len()), None);
    }
    entries
}

fn moved(order: &[Entry], entry: Entry, to: usize, is_premium: bool) -> Vec<Entry> {
    let mut moved: Vec<Entry> = order.to_vec();
    moved.retain(|other| *other != entry);
    if moved.len() == order.len() {
        return moved;
    }
    moved.insert(to.min(moved.len()), entry);
    if !is_premium {
        moved.retain(Option::is_some);
        moved.insert(0, None);
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_folder_takes_the_place_of_the_other() {
        let order = [None, Some(1), Some(2), Some(3)];
        let down = moved(&order, Some(1), 3, false);
        assert_eq!(down, [None, Some(2), Some(3), Some(1)]);
        let up = moved(&order, Some(3), 1, false);
        assert_eq!(up, [None, Some(3), Some(1), Some(2)]);
        assert_eq!(moved(&order, Some(9), 1, false), order);
    }

    #[test]
    fn only_premium_moves_all_chats() {
        let order = [None, Some(1), Some(2)];
        assert_eq!(moved(&order, None, 1, false), order);
        assert_eq!(moved(&order, Some(1), 0, false), order);
        assert_eq!(moved(&order, None, 1, true), [Some(1), None, Some(2)]);
    }
}
