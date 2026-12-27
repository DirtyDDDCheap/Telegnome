//! Files dragged over the list: a chat they rest on opens, one they are dropped on sends them.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

use crate::components::media_drag;
use crate::modules::communities;

const OPEN_DELAY: Duration = Duration::from_millis(600);
const DROP_CLASS: &str = "drop-row";

struct Over {
    chat_id: i64,
    row: glib::WeakRef<gtk::Widget>,
    /// Opens the chat, unless it has done so.
    timer: Rc<RefCell<Option<glib::SourceId>>>,
}

impl Drop for Over {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        if let Some(row) = self.row.upgrade() {
            row.remove_css_class(DROP_CLASS);
        }
    }
}

pub fn install(
    list: &gtk::ListView,
    on_open: impl Fn(i64) + 'static,
    on_drop: impl Fn(i64, Vec<PathBuf>) + 'static,
) {
    let over: Rc<RefCell<Option<Over>>> = Rc::default();
    let on_open = Rc::new(on_open);
    let target = media_drag::target();
    let follow = {
        let over = over.clone();
        move |target: &gtk::DropTarget, x: f64, y: f64| {
            let Some((chat_id, row)) = target.widget().and_then(|list| chat_at(&list, x, y)) else {
                over.take();
                return gdk::DragAction::empty();
            };
            let is_same = over
                .borrow()
                .as_ref()
                .is_some_and(|over| over.chat_id == chat_id);
            if !is_same {
                over.take();
                over.replace(Some(hover(chat_id, &row, on_open.clone())));
            }
            gdk::DragAction::COPY
        }
    };
    target.connect_enter(follow.clone());
    target.connect_motion(follow);
    let left = over.clone();
    target.connect_leave(move |_| {
        left.take();
    });
    target.connect_drop(move |target, value, x, y| {
        over.take();
        let paths = media_drag::paths(value);
        let chat = target.widget().and_then(|list| chat_at(&list, x, y));
        let Some((chat_id, _)) = chat.filter(|_| !paths.is_empty()) else {
            return false;
        };
        on_drop(chat_id, paths);
        true
    });
    list.add_controller(target);
}

fn hover(chat_id: i64, row: &gtk::Widget, on_open: Rc<impl Fn(i64) + 'static>) -> Over {
    row.add_css_class(DROP_CLASS);
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let running = timer.clone();
    let id = glib::timeout_add_local_once(OPEN_DELAY, move || {
        running.take();
        on_open(chat_id);
    });
    timer.replace(Some(id));
    Over {
        chat_id,
        row: row.downgrade(),
        timer,
    }
}

/// The chat's id and the list's own widget of its row. Rows carry the id as their name.
pub(super) fn chat_at(list: &gtk::Widget, x: f64, y: f64) -> Option<(i64, gtk::Widget)> {
    let picked = list.pick(x, y, gtk::PickFlags::DEFAULT)?;
    let row = std::iter::successors(Some(picked), gtk::Widget::parent)
        .find(|widget| widget.parent().as_ref() == Some(list))?;
    let chat_id = row.first_child()?.widget_name().parse().ok()?;
    communities::from_row_id(chat_id)
        .is_none()
        .then_some((chat_id, row))
}
