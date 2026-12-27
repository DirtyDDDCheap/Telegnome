//! Ctrl+Tab: the chats opened last. Tab goes through them while Ctrl is held, and letting go
//! opens the picked one.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib, pango};
use relm4::{adw, gtk};

use super::SelectDirection;
use crate::components::chat_tile::{ChatTileData, bind_avatar};
use crate::modules::store::SharedStore;

pub const LIMIT: usize = 8;
const PER_ROW: usize = 4;
const AVATAR_SIZE: i32 = 50;
const PICKED_CLASS: &str = "picked";

pub struct RecentSwitcher {
    dialog: adw::Dialog,
    tiles: Vec<(i64, gtk::Button)>,
    picked: Cell<usize>,
}

impl RecentSwitcher {
    /// The chat before the open one is picked at first. `None` without any chat to go to.
    pub fn present(
        parent: &impl IsA<gtk::Widget>,
        store: &SharedStore,
        ids: &[i64],
        on_open: impl Fn(i64) + 'static,
    ) -> Option<Rc<Self>> {
        let store = store.borrow();
        let chats: Vec<_> = ids.iter().filter_map(|id| store.chats.get(id)).collect();
        if chats.is_empty() {
            return None;
        }
        let grid = gtk::Grid::builder()
            .css_classes(["recent-chats"])
            .halign(gtk::Align::Center)
            .build();
        grid.update_property(&[gtk::accessible::Property::Label(&gettext("Recent Chats"))]);
        let mut tiles = Vec::with_capacity(chats.len());
        for (index, chat) in chats.into_iter().take(LIMIT).enumerate() {
            let button = tile(&ChatTileData::from_chat(&store, chat, false));
            grid.attach(
                &button,
                (index % PER_ROW) as i32,
                (index / PER_ROW) as i32,
                1,
                1,
            );
            tiles.push((chat.id, button));
        }

        let dialog = adw::Dialog::builder()
            .title(gettext("Recent Chats"))
            .follows_content_size(true)
            .child(&grid)
            .build();
        let picked = Cell::new(1.min(tiles.len() - 1));
        let switcher = Rc::new(Self {
            dialog,
            tiles,
            picked,
        });
        let on_open = Rc::new(on_open);
        for (id, button) in &switcher.tiles {
            let (dialog, on_open, id) = (switcher.dialog.downgrade(), on_open.clone(), *id);
            button.connect_clicked(move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
                on_open(id);
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&switcher);
        // The window and its shortcuts get no keys while a dialog is open.
        keys.connect_key_pressed(move |_, key, _, state| {
            let is_back = state.contains(gdk::ModifierType::SHIFT_MASK);
            let direction = match key {
                gdk::Key::Tab if !is_back => SelectDirection::Next,
                gdk::Key::Tab | gdk::Key::ISO_Left_Tab => SelectDirection::Previous,
                gdk::Key::Right | gdk::Key::Down => SelectDirection::Next,
                gdk::Key::Left | gdk::Key::Up => SelectDirection::Previous,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(switcher) = weak.upgrade() {
                switcher.step(direction);
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(&switcher);
        keys.connect_key_released(move |_, key, _, _| {
            if let Some(switcher) = weak.upgrade()
                && is_control(key)
            {
                switcher.open_picked();
            }
        });
        switcher.dialog.add_controller(keys);
        switcher.show_picked();
        switcher.dialog.present(Some(parent));
        Some(switcher)
    }

    pub fn is_open(&self) -> bool {
        self.dialog.is_mapped()
    }

    pub fn step(&self, direction: SelectDirection) {
        let count = self.tiles.len();
        self.picked.set(match direction {
            SelectDirection::Next => (self.picked.get() + 1) % count,
            SelectDirection::Previous => (self.picked.get() + count - 1) % count,
        });
        self.show_picked();
    }

    pub fn open_picked(&self) {
        self.tiles[self.picked.get()].1.emit_clicked();
    }

    fn show_picked(&self) {
        for (index, (_, button)) in self.tiles.iter().enumerate() {
            if index == self.picked.get() {
                button.add_css_class(PICKED_CLASS);
                // Read out by a screen reader, and Enter opens it.
                self.dialog.set_focus(Some(button));
            } else {
                button.remove_css_class(PICKED_CLASS);
            }
        }
    }
}

pub fn is_control(key: gdk::Key) -> bool {
    matches!(key, gdk::Key::Control_L | gdk::Key::Control_R)
}

fn tile(data: &ChatTileData) -> gtk::Button {
    let avatar = adw::Avatar::builder()
        .size(AVATAR_SIZE)
        .show_initials(true)
        .build();
    let special = data.special;
    bind_avatar(
        &avatar,
        &Rc::default(),
        &data.title,
        data.photo.as_ref(),
        special,
    );
    let name = gtk::Label::builder()
        .label(&data.title)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(12)
        .css_classes(["caption"])
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&avatar);
    content.append(&name);
    gtk::Button::builder()
        .child(&content)
        .tooltip_text(&data.title)
        .css_classes(["flat", "recent-chat"])
        .build()
}
