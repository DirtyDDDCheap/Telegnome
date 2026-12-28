//! The buttons behind a chat's row, which a swipe uncovers: read and pin at its start, mute,
//! delete and archive at its end.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::{gettext, pgettext};
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::enums::ChatList as TdChatList;

use crate::components::swipe::{self, Slide, Swiped, Way};
use crate::features::chat_removal;
use crate::features::sidebar::row_actions::ShownList;
use crate::modules::communities;
use crate::modules::store::{self, SharedStore};

const BUTTON_WIDTH: i32 = 72;
/// Of the buttons' width. Beyond them the row resists.
const RESISTANCE: f64 = 0.2;
/// Of their width, for them to stay.
const STAYS: f64 = 0.4;

struct RowButton {
    label: String,
    icon: &'static str,
    action: &'static str,
    class: &'static str,
}

/// What a chat's row has behind its start and its end.
fn buttons_of(store: &SharedStore, list: &TdChatList, chat_id: i64) -> [Vec<RowButton>; 2] {
    let store = store.borrow();
    let chat = store
        .chats
        .get(&chat_id)
        .filter(|_| communities::from_row_id(chat_id).is_none());
    let Some(chat) = chat else {
        return [Vec::new(), Vec::new()];
    };
    let button = |label, icon, action, class| RowButton {
        label,
        icon,
        action,
        class,
    };
    let is_archived = store::list_order(chat, &TdChatList::Archive) != 0;
    let read = if chat.unread_count > 0 || chat.is_marked_as_unread {
        pgettext("Swipe button", "Read")
    } else {
        pgettext("Swipe button", "Unread")
    };
    let pin = if store::is_pinned(chat, list) {
        gettext("Unpin")
    } else {
        gettext("Pin")
    };
    let mute = if store.is_muted(chat) {
        pgettext("Swipe button", "Unmute")
    } else {
        pgettext("Swipe button", "Mute")
    };
    let archive = if is_archived {
        gettext("Unarchive")
    } else {
        gettext("Archive")
    };

    let mut start = Vec::new();
    if !is_archived {
        start.push(button(
            read,
            "ggram-double-check-symbolic",
            "chat.read",
            "read",
        ));
    }
    start.push(button(pin, "ggram-pin-symbolic", "chat.pin", "pin"));
    if store.is_saved_messages(chat) {
        return [start, Vec::new()];
    }
    let mut end = vec![button(mute, "ggram-bell-symbolic", "chat.mute", "mute")];
    let can_delete = chat_removal::menu_entries(&store, chat)
        .iter()
        .any(|entry| entry.action == chat_removal::DELETE);
    if can_delete {
        end.push(button(
            gettext("Delete"),
            "ggram-delete-symbolic",
            chat_removal::DELETE,
            "delete",
        ));
    }
    end.push(button(
        archive,
        "ggram-archive-symbolic",
        "chat.archive",
        "archive",
    ));
    [start, end]
}

struct Parts {
    store: SharedStore,
    shown: ShownList,
    /// Over the whole list while a row is moved: a click beside the buttons closes them.
    cover: gtk::Overlay,
    behind: gtk::CenterBox,
    slide: Slide,
    /// The chat whose row it is.
    chat_id: Cell<i64>,
    /// Where it was before the fingers.
    from: Cell<f64>,
    /// How wide the buttons at the start and at the end are.
    widths: Cell<(f64, f64)>,
}

#[derive(Clone)]
pub(super) struct SwipeButtons(Rc<Parts>);

impl SwipeButtons {
    pub(super) fn new(stage: &gtk::Overlay, store: SharedStore, shown: ShownList) -> Self {
        let behind = gtk::CenterBox::builder()
            .valign(gtk::Align::Start)
            .overflow(gtk::Overflow::Hidden)
            .build();
        let slide = Slide::new(&["swiped-row"]);
        let cover = gtk::Overlay::builder()
            .child(&gtk::Box::new(gtk::Orientation::Vertical, 0))
            .visible(false)
            .build();
        cover.add_overlay(&behind);
        cover.add_overlay(&slide.root);
        stage.add_overlay(&cover);
        let buttons = Self(Rc::new(Parts {
            store,
            shown,
            cover,
            behind,
            slide,
            chat_id: Cell::default(),
            from: Cell::default(),
            widths: Cell::default(),
        }));

        let click = gtk::GestureClick::builder().button(0).build();
        let this = buttons.clone_weak();
        click.connect_pressed(move |_, _, _, _| this.run(Self::close));
        buttons.0.cover.add_controller(click);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let this = buttons.clone_weak();
        wheel.connect_scroll(move |_, _, _| {
            this.run(Self::close);
            glib::Propagation::Proceed
        });
        buttons.0.cover.add_controller(wheel);
        let keys = gtk::EventControllerKey::new();
        let this = buttons.clone_weak();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            this.run(Self::close);
            glib::Propagation::Stop
        });
        buttons.0.cover.add_controller(keys);
        swipe::install(stage, buttons.clone());
        buttons
    }

    fn clone_weak(&self) -> Weak {
        Weak(Rc::downgrade(&self.0))
    }

    /// After the list changed: the row may be elsewhere or somebody else's by now.
    pub(super) fn check(&self) {
        let Some(row) = self.0.slide.row() else {
            return;
        };
        let is_same = row.is_mapped()
            && row
                .first_child()
                .is_some_and(|tile| tile.widget_name() == self.0.chat_id.get().to_string());
        if !is_same {
            self.close_now();
        }
    }

    pub(super) fn close_now(&self) {
        self.0.slide.drop_row();
        self.0.cover.set_visible(false);
    }

    fn close(&self) {
        let this = self.clone_weak();
        self.0.slide.settle(0.0, move || this.run(Self::close_now));
    }

    fn widths(&self) -> (f64, f64) {
        self.0.widths.get()
    }

    fn put_behind(&self, chat_id: i64) {
        let [start, end] = buttons_of(&self.0.store, &self.0.shown.borrow(), chat_id);
        let side = |buttons: Vec<RowButton>| {
            let side = gtk::Box::builder().homogeneous(true).build();
            for button in buttons {
                side.append(&self.button(button, chat_id));
            }
            side
        };
        let (start, end) = (side(start), side(end));
        self.0.behind.set_start_widget(Some(&start));
        self.0.behind.set_end_widget(Some(&end));
        // A long word makes all of them wider.
        let width = |side: &gtk::Box| f64::from(side.measure(gtk::Orientation::Horizontal, -1).1);
        self.0.widths.set((width(&start), width(&end)));
    }

    fn button(&self, button: RowButton, chat_id: i64) -> gtk::Button {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .valign(gtk::Align::Center)
            .build();
        content.append(
            &gtk::Image::builder()
                .icon_name(button.icon)
                .pixel_size(20)
                .halign(gtk::Align::Center)
                .css_classes(["swipe-circle"])
                .build(),
        );
        content.append(
            &gtk::Label::builder()
                .label(&button.label)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        let widget = gtk::Button::builder()
            .child(&content)
            .width_request(BUTTON_WIDTH)
            .css_classes(["swipe-button", button.class])
            .build();
        let this = self.clone_weak();
        widget.connect_clicked(move |widget| {
            let _ = widget.activate_action(button.action, Some(&chat_id.to_variant()));
            this.run(Self::close);
        });
        widget
    }
}

struct Weak(std::rc::Weak<Parts>);

impl Weak {
    fn run(&self, run: fn(&SwipeButtons)) {
        if let Some(parts) = self.0.upgrade() {
            run(&SwipeButtons(parts));
        }
    }
}

/// The chat row of the list under a point, and the chat it shows.
fn row_under(stage: &gtk::Widget, x: f64, y: f64) -> Option<(gtk::Widget, i64)> {
    let picked = stage.pick(x, y, gtk::PickFlags::DEFAULT);
    let row = std::iter::successors(picked, |widget| widget.parent()).find(|widget| {
        widget
            .parent()
            .is_some_and(|parent| parent.is::<gtk::ListView>())
    })?;
    let chat_id = row.first_child()?.widget_name().parse().ok()?;
    Some((row, chat_id))
}

impl Swiped for SwipeButtons {
    fn begin(&self, _: Way, x: f64, y: f64) -> bool {
        let Some(stage) = self.0.cover.parent() else {
            return false;
        };
        if self.0.slide.row().is_some() {
            // The open one goes on from where it is.
            self.0.from.set(self.0.slide.offset());
            return true;
        }
        let Some((row, chat_id)) = row_under(&stage, x, y) else {
            return false;
        };
        self.put_behind(chat_id);
        if self.widths() == (0.0, 0.0) {
            return false;
        }
        self.0.cover.set_visible(true);
        let Some(place) = self.0.slide.lift(&row, &stage) else {
            self.0.cover.set_visible(false);
            return false;
        };
        let behind = &self.0.behind;
        behind.set_margin_top(place.y().max(0.0) as i32);
        behind.set_margin_start(place.x() as i32);
        behind.set_margin_end((stage.width() as f32 - place.x() - place.width()).max(0.0) as i32);
        behind.set_height_request(place.height() as i32);
        self.0.chat_id.set(chat_id);
        self.0.from.set(0.0);
        true
    }

    fn moved(&self, offset: f64) {
        let (start, end) = self.widths();
        let offset = self.0.from.get() + offset;
        let offset = held(offset, start, end);
        self.0.slide.move_to(offset);
        // The row doesn't cover those of the other side any more when it is far away.
        let behind = &self.0.behind;
        for (side, is_shown) in [
            (behind.start_widget(), offset >= 0.0),
            (behind.end_widget(), offset <= 0.0),
        ] {
            if let Some(side) = side {
                side.set_child_visible(is_shown);
            }
        }
    }

    fn end(&self) {
        let (start, end) = self.widths();
        let offset = self.0.slide.offset();
        let stop = if start > 0.0 && offset > start * STAYS {
            start
        } else if end > 0.0 && offset < -end * STAYS {
            -end
        } else {
            return self.close();
        };
        self.0.slide.settle(stop, || {});
    }
}

fn held(offset: f64, start: f64, end: f64) -> f64 {
    let inside = offset.clamp(-end, start);
    inside + (offset - inside) * RESISTANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resists_beyond_the_buttons() {
        assert_eq!(held(-100.0, 144.0, 216.0), -100.0);
        assert_eq!(held(-316.0, 144.0, 216.0), -236.0);
        assert_eq!(held(50.0, 0.0, 216.0), 10.0);
    }
}
