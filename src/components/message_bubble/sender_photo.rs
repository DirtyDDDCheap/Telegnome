//! The photo of a message's sender beside it.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use relm4::gtk::{gdk, graphene, prelude::*};
use relm4::{adw, gtk};

use super::{LIST_AVATAR, MessageRow, add_click};
use crate::components::avatar;
use crate::features::members::person_menu;

pub(super) const BUBBLE_AVATAR: i32 = 32;

/// Only made for a row that shows one: an `adw::Avatar` measures its letters with every new
/// name, which took a quarter of the time of a whole row, also in rows without a photo.
pub(super) struct SenderPhoto {
    row: gtk::Box,
    is_list: bool,
    avatar: OnceCell<adw::Avatar>,
    file: Rc<Cell<i32>>,
    message_id: Rc<Cell<i64>>,
    shown: Rc<RefCell<Option<MessageRow>>>,
}

impl SenderPhoto {
    pub(super) fn new(
        row: &gtk::Box,
        is_list: bool,
        message_id: Rc<Cell<i64>>,
        shown: Rc<RefCell<Option<MessageRow>>>,
    ) -> Self {
        Self {
            row: row.clone(),
            is_list,
            avatar: OnceCell::new(),
            file: Rc::default(),
            message_id,
            shown,
        }
    }

    pub(super) fn bind(&self, message: Option<&MessageRow>) {
        let Some(message) = message else {
            if let Some(avatar) = self.avatar.get() {
                avatar.set_visible(false);
                avatar::bind(avatar, &self.file, None);
            }
            return;
        };
        let avatar = self.avatar.get_or_init(|| self.make(&message.author));
        avatar.set_visible(true);
        avatar.set_text(Some(&message.author));
        avatar::bind(avatar, &self.file, message.photo.as_ref());
    }

    /// It gets its name before its place: measuring the letters asks for a style, and that of
    /// the whole row with it.
    fn make(&self, name: &str) -> adw::Avatar {
        let (size, valign) = if self.is_list {
            (LIST_AVATAR, gtk::Align::Start)
        } else {
            (BUBBLE_AVATAR, gtk::Align::End)
        };
        let avatar = adw::Avatar::builder()
            .size(size)
            .valign(valign)
            .show_initials(true)
            .text(name)
            .build();
        add_click(avatar.upcast_ref(), self.message_id.clone(), "msg.profile");
        add_person_menu(&avatar, &self.row, self.shown.clone());
        self.row.prepend(&avatar);
        avatar
    }
}

/// The menu hangs on the row: the photo lays out only itself.
fn add_person_menu(avatar: &adw::Avatar, row: &gtk::Box, shown: Rc<RefCell<Option<MessageRow>>>) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let row = row.downgrade();
    click.connect_pressed(move |click, _, x, y| {
        let (Some(avatar), Some(row)) = (click.widget(), row.upgrade()) else {
            return;
        };
        let shown = shown.borrow();
        let Some(message) = shown.as_ref().filter(|message| message.shows_author) else {
            return;
        };
        let point = graphene::Point::new(x as f32, y as f32);
        if let Some(place) = avatar.compute_point(&row, &point) {
            click.set_state(gtk::EventSequenceState::Claimed);
            let place = (f64::from(place.x()), f64::from(place.y()));
            person_menu::popup(row.upcast_ref(), message.chat_id, &message.sender, place);
        }
    });
    avatar.add_controller(click);
}
