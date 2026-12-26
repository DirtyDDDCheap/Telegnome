//! A dialog that creates or edits a chat folder.

mod chat_picker;
mod draft;
mod links;
mod membership;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::accessible::Property;
use relm4::{adw, gtk};
use tdlib_rs::enums;
use tdlib_rs::functions;
use tdlib_rs::types::ChatFolder;

use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::widgets::confirm;
use crate::libs::tdlib::{self, TdError, call, option_integer};
use crate::modules::store::SharedStore;
use draft::Kind;
use links::Links;

pub use membership::present as present_membership;

const DIALOG_WIDTH: i32 = 440;
const DIALOG_HEIGHT: i32 = 640;
/// Without Premium; TDLib tells the real one.
const CHOSEN_MAX: usize = 100;

struct Editor {
    store: SharedStore,
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    save: gtk::Button,
    folder_id: Option<i32>,
    /// What the server has.
    saved: ChatFolder,
    draft: RefCell<ChatFolder>,
    included: ChatRows,
    excluded: ChatRows,
    chosen_max: Cell<usize>,
}

/// A new folder that starts with these chats.
pub fn create(parent: &impl IsA<gtk::Widget>, store: &SharedStore, chat_ids: Vec<i64>) {
    present(parent, store, None, draft::new_folder(chat_ids));
}

/// Reads the folder first: another device may have changed it.
pub fn edit(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    folder_id: i32,
    on_error: impl Fn(String) + 'static,
) {
    let (parent, store) = (parent.clone().upcast::<gtk::Widget>(), store.clone());
    relm4::spawn_local(async move {
        match load(folder_id).await {
            Ok(folder) => present(&parent, &store, Some(folder_id), folder),
            Err(error) => on_error(error.to_string()),
        }
    });
}

pub fn ask_delete(
    parent: &impl IsA<gtk::Widget>,
    folder_id: i32,
    on_done: impl Fn(Result<(), TdError>) + Clone + 'static,
) {
    confirm(
        parent,
        &gettext("Delete Folder?"),
        &gettext("The chats in the folder stay in your chat list"),
        &gettext("_Delete"),
        move || {
            let on_done = on_done.clone();
            relm4::spawn_local(async move {
                let request =
                    functions::delete_chat_folder(folder_id, Vec::new(), tdlib::client_id());
                on_done(call(request).await.map(|_| ()));
            });
        },
    );
}

pub async fn create_folder(folder: ChatFolder) -> Result<(), TdError> {
    call(functions::create_chat_folder(folder, tdlib::client_id()))
        .await
        .map(|_| ())
}

async fn load(folder_id: i32) -> Result<ChatFolder, TdError> {
    let enums::ChatFolder::ChatFolder(folder) =
        call(functions::get_chat_folder(folder_id, tdlib::client_id())).await?;
    Ok(folder)
}

async fn update(folder_id: i32, folder: ChatFolder) -> Result<(), TdError> {
    let request = functions::edit_chat_folder(folder_id, folder, tdlib::client_id());
    call(request).await.map(|_| ())
}

/// Loads the chats that the store doesn't know yet.
async fn ensure_chats(store: &SharedStore, chat_ids: &[i64]) {
    for &chat_id in chat_ids {
        if store.borrow().chats.contains_key(&chat_id) {
            continue;
        }
        if let Ok(enums::Chat::Chat(chat)) =
            call(functions::get_chat(chat_id, tdlib::client_id())).await
        {
            store.borrow_mut().chats.entry(chat_id).or_insert(chat);
        }
    }
}

fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    folder_id: Option<i32>,
    folder: ChatFolder,
) {
    let (title, save) = match folder_id {
        Some(_) => (gettext("Edit Folder"), gettext("_Save")),
        None => (gettext("Create Folder"), gettext("Cr_eate")),
    };
    let save = gtk::Button::builder()
        .label(save)
        .use_underline(true)
        .css_classes(["suggested-action"])
        .build();
    let cancel = gtk::Button::builder()
        .label(gettext("_Cancel"))
        .use_underline(true)
        .build();
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&save);

    let page = adw::PreferencesPage::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(DIALOG_WIDTH)
        .content_height(DIALOG_HEIGHT)
        .child(&view)
        .build();

    let name = adw::EntryRow::builder()
        .title(gettext("Folder Name"))
        .text(&folder.name.text.text)
        .max_length(draft::NAME_MAX)
        .build();
    let name_group = adw::PreferencesGroup::new();
    name_group.add(&name);
    page.add(&name_group);

    let editor = Rc::new(Editor {
        store: store.clone(),
        dialog: dialog.clone(),
        toasts,
        save: save.clone(),
        folder_id,
        saved: folder.clone(),
        draft: RefCell::new(folder),
        included: ChatRows::new(
            &gettext("Included Chats"),
            &gettext("Choose chats or types of chats that will appear in this folder."),
        ),
        excluded: ChatRows::new(
            &gettext("Excluded Chats"),
            &gettext("Choose chats or types of chats that will not appear in this folder."),
        ),
        chosen_max: Cell::new(CHOSEN_MAX),
    });

    for kind in Kind::INCLUDED {
        editor.included.kinds.add(&editor.kind_row(kind));
    }
    for kind in Kind::EXCLUDED {
        editor.excluded.kinds.add(&editor.kind_row(kind));
    }
    page.add(&editor.included.kinds);
    page.add(&editor.included.chats);
    page.add(&editor.excluded.kinds);
    page.add(&editor.excluded.chats);

    let links = folder_id.map(|folder_id| Links::new(&editor, folder_id));
    if let (Some(folder_id), Some(links)) = (folder_id, &links) {
        page.add(links.widget());
        page.add(&editor.delete_group(folder_id));
    }

    let this = Rc::downgrade(&editor);
    name.connect_changed(move |name| {
        if let Some(this) = this.upgrade() {
            draft::set_name(&mut this.draft.borrow_mut(), name.text().trim());
            this.changed();
        }
    });
    let button = save.clone();
    name.connect_entry_activated(move |_| {
        if button.is_sensitive() {
            button.emit_clicked();
        }
    });
    let this = Rc::downgrade(&editor);
    save.connect_clicked(move |_| {
        if let Some(this) = this.upgrade() {
            this.save();
        }
    });
    let closing = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
    });
    dialog.connect_close_attempt(|dialog| {
        let closing = dialog.clone();
        confirm(
            dialog,
            &gettext("Discard Changes?"),
            &gettext("Are you sure you want to discard all changes?"),
            &gettext("_Discard"),
            move || {
                closing.force_close();
            },
        );
    });

    editor.changed();
    dialog.present(Some(parent));
    if folder_id.is_none() {
        name.grab_focus();
    }

    let this = editor.clone();
    relm4::spawn_local(async move {
        let chat_ids = {
            let draft = this.draft.borrow();
            [draft::included(&draft), draft.excluded_chat_ids.clone()].concat()
        };
        ensure_chats(&this.store, &chat_ids).await;
        this.show_chats();
        if let Some(max) = option_integer("chat_folder_chosen_chat_count_max").await {
            this.chosen_max
                .set(usize::try_from(max).unwrap_or(CHOSEN_MAX));
        }
    });

    // The dialog keeps the editor alive, which its widgets hold weakly.
    let kept = RefCell::new(Some((editor, links)));
    dialog.connect_closed(move |_| {
        if let Some((_, Some(links))) = kept.take() {
            links.clear();
        }
    });
}

impl Editor {
    fn toast(&self, text: &str) {
        // A plain title is cut off after one line.
        let label = gtk::Label::builder()
            .label(text)
            .wrap(true)
            .css_classes(["heading"])
            .build();
        self.toasts
            .add_toast(adw::Toast::builder().custom_title(&label).build());
    }

    fn is_changed(&self) -> bool {
        *self.draft.borrow() != self.saved
    }

    fn changed(&self) {
        let is_changed = self.is_changed();
        self.dialog.set_can_close(!is_changed);
        let has_name = !self.draft.borrow().name.text.text.is_empty();
        self.save.set_sensitive(has_name && is_changed);
    }

    fn save(self: &Rc<Self>) {
        let folder = self.draft.borrow().clone();
        if let Some(problem) = draft::problem(&folder) {
            return self.toast(&problem);
        }

        self.save.set_sensitive(false);
        let this = self.clone();
        relm4::spawn_local(async move {
            let result = match this.folder_id {
                Some(folder_id) => update(folder_id, folder).await,
                None => create_folder(folder).await,
            };
            match result {
                Ok(()) => this.dialog.force_close(),
                Err(error) => {
                    this.toast(&error.to_string());
                    this.changed();
                }
            }
        });
    }

    fn kind_row(self: &Rc<Self>, kind: Kind) -> adw::SwitchRow {
        let row = adw::SwitchRow::builder()
            .title(kind.label())
            .active(kind.is_on(&self.draft.borrow()))
            .build();
        let this = Rc::downgrade(self);
        row.connect_active_notify(move |row| {
            if let Some(this) = this.upgrade() {
                *kind.flag(&mut this.draft.borrow_mut()) = row.is_active();
                this.changed();
            }
        });
        row
    }

    fn delete_group(self: &Rc<Self>, folder_id: i32) -> adw::PreferencesGroup {
        let row = adw::ButtonRow::builder()
            .title(gettext("Delete Folder"))
            .build();
        row.add_css_class("destructive-action");
        let this = Rc::downgrade(self);
        row.connect_activated(move |row| {
            let this = this.clone();
            ask_delete(row, folder_id, move |result| {
                let Some(this) = this.upgrade() else {
                    return;
                };
                match result {
                    Ok(()) => this.dialog.force_close(),
                    Err(error) => this.toast(&error.to_string()),
                }
            });
        });
        let group = adw::PreferencesGroup::new();
        group.add(&row);
        group
    }

    /// Both lists: a chat added to one leaves the other.
    fn show_chats(self: &Rc<Self>) {
        for is_included in [true, false] {
            let rows = self.chat_ids(is_included);
            let rows = rows
                .into_iter()
                .filter_map(|chat_id| self.chat_row(chat_id, is_included));
            let rows = rows.chain([self.add_row(is_included)]).collect();
            self.rows(is_included).replace(rows);
        }
    }

    fn rows(&self, is_included: bool) -> &ChatRows {
        if is_included {
            &self.included
        } else {
            &self.excluded
        }
    }

    fn chat_ids(&self, is_included: bool) -> Vec<i64> {
        let draft = self.draft.borrow();
        if is_included {
            draft::included(&draft)
        } else {
            draft.excluded_chat_ids.clone()
        }
    }

    fn set_chats(self: &Rc<Self>, chat_ids: &[i64], is_included: bool) {
        if is_included {
            draft::set_included(&mut self.draft.borrow_mut(), chat_ids);
        } else {
            draft::set_excluded(&mut self.draft.borrow_mut(), chat_ids);
        }
        self.changed();
        self.show_chats();
    }

    fn chat_row(self: &Rc<Self>, chat_id: i64, is_included: bool) -> Option<gtk::Widget> {
        let store = self.store.borrow();
        let chat = store.chats.get(&chat_id)?;
        let tile = ChatTile::new(TileLayout {
            avatar_size: 32,
            row_spacing: 0,
            has_subtitle: false,
            is_heading: false,
            has_online_dot: false,
        });
        tile.bind(&ChatTileData::from_chat(&store, chat, false));
        tile.root.set_hexpand(true);

        let remove = icon_button("ggram-close-symbolic", &gettext("Remove"));
        let this = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                let mut chat_ids = this.chat_ids(is_included);
                chat_ids.retain(|id| *id != chat_id);
                this.set_chats(&chat_ids, is_included);
            }
        });

        let content = gtk::Box::builder()
            .spacing(8)
            .margin_start(12)
            .margin_end(8)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        content.append(&tile.root);
        content.append(&remove);
        let row = adw::PreferencesRow::builder()
            .activatable(false)
            .title(store.display_title(chat))
            .child(&content)
            .build();
        Some(row.upcast())
    }

    fn add_row(self: &Rc<Self>, is_included: bool) -> gtk::Widget {
        let row = adw::ButtonRow::builder()
            .title(gettext("Add Chats"))
            .start_icon_name("list-add-symbolic")
            .build();
        let this = Rc::downgrade(self);
        row.connect_activated(move |row| {
            let Some(this) = this.upgrade() else {
                return;
            };
            let request = chat_picker::Request {
                title: if is_included {
                    gettext("Included Chats")
                } else {
                    gettext("Excluded Chats")
                },
                picked: this.chat_ids(is_included),
                among: None,
                limit: this.chosen_max.get(),
            };
            let store = this.store.clone();
            let this = Rc::downgrade(&this);
            chat_picker::present(row, &store, request, move |chat_ids| {
                if let Some(this) = this.upgrade() {
                    this.set_chats(&chat_ids, is_included);
                }
            });
        });
        row.upcast()
    }
}

/// The kinds of chats of one side, and under them its chats.
struct ChatRows {
    kinds: adw::PreferencesGroup,
    chats: adw::PreferencesGroup,
    shown: RefCell<Vec<gtk::Widget>>,
}

impl ChatRows {
    fn new(title: &str, description: &str) -> Self {
        Self {
            kinds: adw::PreferencesGroup::builder()
                .title(title)
                .description(description)
                .build(),
            chats: adw::PreferencesGroup::new(),
            shown: RefCell::default(),
        }
    }

    fn replace(&self, rows: Vec<gtk::Widget>) {
        for row in self.shown.take() {
            self.chats.remove(&row);
        }
        for row in &rows {
            self.chats.add(row);
        }
        self.shown.replace(rows);
    }
}

fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.update_property(&[Property::Label(label)]);
    button
}
