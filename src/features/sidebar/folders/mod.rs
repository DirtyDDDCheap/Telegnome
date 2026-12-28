pub mod strip;

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{ComponentParts, ComponentSender, SimpleComponent, gtk};
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::types::ChatListFolder;

use crate::components::badge::Badge;
use crate::components::widgets::{IdAction, MenuEntry, add_context_menu, fill_menu, id_actions};
use crate::features::folder_editor;
use crate::modules::store::{SharedStore, Store};
use strip::TabStrip;

fn all_chats() -> String {
    gettext("All Chats")
}

/// The folder tabs above the chat list: "All Chats" where TDLib puts the main list, then one
/// tab per folder, each with its unread chats. Hidden without folders and in the archive.
pub struct Folders {
    store: SharedStore,
    strip: TabStrip,
    tabs: Vec<Tab>,
    selected: TdChatList,
    is_archive_shown: bool,
}

struct Tab {
    list: TdChatList,
    name: String,
    button: gtk::ToggleButton,
    /// Selected just now: the click that did it, if any, is still to be reported.
    is_new: Rc<Cell<bool>>,
    badge: Badge,
}

#[derive(Debug)]
pub enum FoldersMsg {
    Refresh,
    /// Counts the tabs from 0.
    Select(i32),
    SelectMain,
    ArchiveShown(bool),
    Clear,
}

#[derive(Debug)]
pub enum FoldersOutput {
    /// The lists with a tab changed.
    Changed(Vec<TdChatList>),
    Select(TdChatList),
    /// No tab has this number, or no tabs show.
    NoTab(u32),
    /// The selected tab was clicked once more.
    ScrollToTop,
    Toast(String),
}

/// The items of a tab's menu. Creating a folder needs no id.
#[derive(Clone, Copy)]
enum MenuAction {
    Edit(i32),
    Delete(i32),
    Create,
}

const MENU_ACTIONS: &[IdAction<MenuAction>] = &[
    IdAction {
        name: "edit",
        msg: |id| MenuAction::Edit(id as i32),
    },
    IdAction {
        name: "delete",
        msg: |id| MenuAction::Delete(id as i32),
    },
    IdAction {
        name: "create",
        msg: |_| MenuAction::Create,
    },
];

#[relm4::component(pub)]
impl SimpleComponent for Folders {
    /// The chat list has the strip too, to move it along.
    type Init = (SharedStore, TabStrip);
    type Input = FoldersMsg;
    type Output = FoldersOutput;

    view! {
        gtk::Overlay {
            add_css_class: "folder-track",
            set_overflow: gtk::Overflow::Hidden,
            set_margin_start: 12,
            set_margin_end: 12,
            set_margin_bottom: 6,
            #[watch]
            set_visible: !model.is_archive_shown && !model.tabs.is_empty(),

            #[wrap(Some)]
            #[name = "scroller"]
            set_child = &gtk::ScrolledWindow {
                set_hscrollbar_policy: gtk::PolicyType::External,
                set_vscrollbar_policy: gtk::PolicyType::Never,
                set_propagate_natural_height: true,

                #[local_ref]
                strip -> TabStrip {},
            },

            #[name = "fade_end"]
            add_overlay = &gtk::Box {
                add_css_class: "folder-fade",
                set_halign: gtk::Align::End,
                set_can_target: false,
                set_visible: false,
            },
        }
    }

    fn init(
        (store, strip): Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let (actions_store, parent) = (store.clone(), root.downgrade());
        let actions = id_actions(MENU_ACTIONS, move |action| {
            if let Some(parent) = parent.upgrade() {
                run_menu(action, &parent, &actions_store, &sender);
            }
        });
        root.insert_action_group("folder", Some(&actions));

        let model = Folders {
            store,
            strip: strip.clone(),
            tabs: Vec::new(),
            selected: TdChatList::Main,
            is_archive_shown: false,
        };
        let widgets = view_output!();
        let fade_end = widgets.fade_end.clone();
        let show_fade = move |adjustment: &gtk::Adjustment| {
            fade_end.set_visible(adjustment.value() + adjustment.page_size() < adjustment.upper());
        };
        let adjustment = widgets.scroller.hadjustment();
        adjustment.connect_changed(show_fade.clone());
        adjustment.connect_value_changed(show_fade);

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: FoldersMsg, sender: ComponentSender<Self>) {
        match msg {
            FoldersMsg::Refresh => self.refresh(&sender),
            FoldersMsg::Select(position) => {
                let Ok(position) = u32::try_from(position) else {
                    return;
                };
                let tab = self.tabs.get(position as usize);
                match tab.filter(|_| !self.is_archive_shown) {
                    Some(tab) => tab.button.emit_clicked(),
                    None => {
                        let _ = sender.output(FoldersOutput::NoTab(position));
                    }
                }
            }
            FoldersMsg::SelectMain => {
                if let Some(tab) = self.tabs.iter().find(|tab| tab.list == TdChatList::Main) {
                    tab.button.emit_clicked();
                }
            }
            FoldersMsg::ArchiveShown(is_shown) => self.is_archive_shown = is_shown,
            FoldersMsg::Clear => {
                self.selected = TdChatList::Main;
                self.refresh(&sender);
            }
        }
    }
}

impl Folders {
    /// Rebuilds the tabs only when the folders change; unread counts just update the badges.
    fn refresh(&mut self, sender: &ComponentSender<Self>) {
        let specs = tab_specs(&self.store.borrow());
        let is_same = specs.len() == self.tabs.len()
            && specs
                .iter()
                .zip(&self.tabs)
                .all(|((list, name), tab)| *list == tab.list && *name == tab.name);
        if !is_same {
            self.rebuild(specs, sender);
        }
        self.update_badges();
    }

    fn rebuild(&mut self, specs: Vec<(TdChatList, String)>, sender: &ComponentSender<Self>) {
        self.strip.clear();
        self.tabs.clear();
        let lists = specs.iter().map(|(list, _)| list.clone()).collect();
        let _ = sender.output(FoldersOutput::Changed(lists));

        let is_kept = specs.iter().any(|(list, _)| *list == self.selected);
        if !is_kept {
            self.selected = TdChatList::Main;
        }
        for (list, name) in specs {
            let group = self.tabs.first().map(|tab| tab.button.clone());
            let tab = new_tab(list, name, group.as_ref(), &self.strip, sender);
            self.strip.append(&tab.button);
            self.tabs.push(tab);
        }

        match self.tabs.iter().find(|tab| tab.list == self.selected) {
            // The button's toggled signal sends `Select`.
            Some(tab) => {
                tab.button.set_active(true);
                tab.is_new.set(false);
            }
            None => {
                let _ = sender.output(FoldersOutput::Select(TdChatList::Main));
            }
        }
    }

    fn update_badges(&self) {
        let store = self.store.borrow();
        for tab in &self.tabs {
            let count = store.unread_count(&tab.list);
            tab.badge.set_count(count);
        }
    }
}

fn run_menu(
    action: MenuAction,
    parent: &gtk::Overlay,
    store: &SharedStore,
    sender: &ComponentSender<Folders>,
) {
    let output = sender.output_sender().clone();
    let on_error = move |error| output.emit(FoldersOutput::Toast(error));
    match action {
        MenuAction::Edit(folder_id) => folder_editor::edit(parent, store, folder_id, on_error),
        MenuAction::Delete(folder_id) => {
            folder_editor::ask_delete(parent, folder_id, move |result| {
                if let Err(error) = result {
                    on_error(error.to_string());
                }
            });
        }
        MenuAction::Create => folder_editor::create(parent, store, Vec::new()),
    }
}

fn tab_menu(list: &TdChatList) -> gio::Menu {
    let entry = |label, action, id: i64| MenuEntry {
        label,
        action,
        target: Some(id.into()),
    };
    let mut entries = Vec::new();
    if let TdChatList::Folder(folder) = list {
        let id = i64::from(folder.chat_folder_id);
        entries.push(entry(gettext("Edit Folder"), "folder.edit", id));
        entries.push(entry(gettext("Delete Folder"), "folder.delete", id));
    }
    entries.push(entry(gettext("Create Folder"), "folder.create", 0));

    let menu = gio::Menu::new();
    fill_menu(&menu, &entries);
    menu
}

/// A toggle in the group of the first tab; its toggled signal sends `Select`.
fn new_tab(
    list: TdChatList,
    name: String,
    group: Option<&gtk::ToggleButton>,
    strip: &TabStrip,
    sender: &ComponentSender<Folders>,
) -> Tab {
    let label = gtk::Label::new(Some(&name));
    let badge = Badge::default();
    badge.set_valign(gtk::Align::Center);
    badge.set_visible(false);

    let content = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    // The tabs fill the track: their spare width goes to both sides.
    content.set_halign(gtk::Align::Center);
    content.append(&label);
    content.append(&badge);

    let button = gtk::ToggleButton::new();
    button.set_child(Some(&content));
    button.set_hexpand(true);
    button.add_css_class("folder-tab");
    if let Some(group) = group {
        button.set_group(Some(group));
    }
    add_context_menu(&button, &tab_menu(&list));

    let selected_list = list.clone();
    let output = sender.output_sender().clone();
    let strip = strip.downgrade();
    let is_new: Rc<Cell<bool>> = Rc::default();
    let toggled = is_new.clone();
    button.connect_toggled(move |button| {
        if button.is_active() {
            toggled.set(true);
            if let Some(strip) = strip.upgrade() {
                strip.select(button);
            }
            output.emit(FoldersOutput::Select(selected_list.clone()));
        }
    });

    let (clicked, output) = (is_new.clone(), sender.output_sender().clone());
    button.connect_clicked(move |_| {
        if !clicked.replace(false) {
            output.emit(FoldersOutput::ScrollToTop);
        }
    });

    Tab {
        list,
        name,
        button,
        is_new,
        badge,
    }
}

/// The tabs in order: "All Chats" at TDLib's main-list position, then the folders. Empty
/// without folders.
fn tab_specs(store: &Store) -> Vec<(TdChatList, String)> {
    if store.chat_folders.is_empty() {
        return Vec::new();
    }

    let mut specs: Vec<(TdChatList, String)> = store
        .chat_folders
        .iter()
        .map(|folder| {
            let list = TdChatList::Folder(ChatListFolder {
                chat_folder_id: folder.id,
            });
            (list, folder.name.text.text.clone())
        })
        .collect();
    let position = usize::try_from(store.main_chat_list_position)
        .unwrap_or_default()
        .min(specs.len());
    specs.insert(position, (TdChatList::Main, all_chats()));
    specs
}
