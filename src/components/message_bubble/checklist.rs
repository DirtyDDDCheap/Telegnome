//! A list of tasks that people tick off inside a bubble.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::functions;
use tdlib_rs::types::{Checklist, ChecklistTask};

use super::card::label;
use crate::components::new_row::part;
use crate::libs::tdlib;
use crate::modules::store;

/// Tells the user something: a text.
pub const NOTICE_ACTION: &str = "msg.notice";

pub fn fill(root: &gtk::Box, chat_id: i64, message_id: i64, list: &Checklist) {
    root.append(&label(&list.title.text, &["heading"]));
    let kind = if list.others_can_mark_tasks_as_done {
        gettext("Group Checklist")
    } else {
        gettext("Checklist")
    };
    root.append(&label(&kind, &["caption", "dim-label"]));

    for task in &list.tasks {
        let texts = texts_of(task, list);
        if list.can_mark_tasks_as_done {
            let check = gtk::CheckButton::builder()
                .active(is_done(task))
                .css_classes(["selection-mode", "task"])
                .child(&texts)
                .build();
            connect(&check, chat_id, message_id, task.id);
            root.append(&check);
        } else {
            let line = part().spacing(8).css_classes(["task"]).build();
            line.append(&mark(is_done(task)));
            line.append(&texts);
            root.append(&line);
        }
    }

    let done = list.tasks.iter().filter(|task| is_done(task)).count();
    let total = gettext("{done} of {total} completed")
        .replace("{done}", &done.to_string())
        .replace("{total}", &list.tasks.len().to_string());
    root.append(&label(&total, &["caption", "dim-label"]));
}

fn is_done(task: &ChecklistTask) -> bool {
    task.completion_date != 0
}

/// The task, and in a shared list who did it.
fn texts_of(task: &ChecklistTask, list: &Checklist) -> gtk::Box {
    let texts = part()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    let name = label(&task.text.text, &[]);
    if is_done(task) && !list.can_mark_tasks_as_done {
        let attributes = gtk::pango::AttrList::new();
        attributes.insert(gtk::pango::AttrInt::new_strikethrough(true));
        name.set_attributes(Some(&attributes));
    }
    texts.append(&name);

    let who = task
        .completed_by
        .as_ref()
        .filter(|_| list.others_can_mark_tasks_as_done)
        .zip(store::shared())
        .map(|(sender, store)| store.borrow().sender_name(sender))
        .filter(|name| !name.is_empty());
    if let Some(who) = who {
        texts.append(&label(&who, &["caption", "dim-label"]));
    }
    texts
}

/// In place of a check that can't be pressed.
fn mark(is_done: bool) -> gtk::Image {
    let mark = gtk::Image::builder()
        .pixel_size(16)
        .valign(gtk::Align::Start)
        .css_classes(["task-mark"])
        .build();
    if is_done {
        mark.set_icon_name(Some("ggram-check-symbolic"));
        mark.set_tooltip_text(Some(&gettext("Completed")));
    } else {
        mark.add_css_class("open");
    }
    mark
}

/// The message comes again once the task is marked, with a new card.
fn connect(check: &gtk::CheckButton, chat_id: i64, message_id: i64, task_id: i32) {
    let is_undoing = Rc::new(Cell::new(false));
    check.connect_toggled(move |check| {
        if is_undoing.get() {
            return;
        }
        let undo = {
            let (check, is_undoing) = (check.downgrade(), is_undoing.clone());
            move |reason: String| {
                let Some(check) = check.upgrade() else { return };
                is_undoing.set(true);
                check.set_active(!check.is_active());
                is_undoing.set(false);
                let _ = check.activate_action(NOTICE_ACTION, Some(&reason.to_variant()));
            }
        };
        if !store::shared().is_some_and(|store| store.borrow().is_premium()) {
            undo(gettext(
                "Completing checklists is available to Premium users.",
            ));
            return;
        }
        let (done, not_done) = if check.is_active() {
            (vec![task_id], Vec::new())
        } else {
            (Vec::new(), vec![task_id])
        };
        let client = tdlib::client_id();
        relm4::spawn_local(async move {
            let marked = functions::mark_checklist_tasks_as_done(
                chat_id, message_id, done, not_done, client,
            );
            if let Err(error) = marked.await {
                undo(error.message);
            }
        });
    });
}
