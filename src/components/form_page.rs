//! A settings page that asks one thing after the other: each step swaps its groups.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};

#[derive(Clone, Default)]
pub struct FormPage {
    pub page: adw::PreferencesPage,
    shown: Rc<RefCell<Vec<adw::PreferencesGroup>>>,
}

impl FormPage {
    pub fn show(&self, groups: Vec<adw::PreferencesGroup>) {
        for group in self.shown.take() {
            self.page.remove(&group);
        }
        for group in &groups {
            self.page.add(group);
        }
        self.shown.replace(groups);
    }
}

pub fn group(description: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder()
        .description(description)
        .build()
}

pub fn group_of(rows: &[&adw::ButtonRow]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    for row in rows {
        group.add(*row);
    }
    group
}

pub fn button(title: &str) -> adw::ButtonRow {
    adw::ButtonRow::builder().title(title).build()
}

pub fn password(title: &str) -> adw::PasswordEntryRow {
    let row = adw::PasswordEntryRow::builder().title(title).build();
    clear_error_on_edit(row.upcast_ref());
    row
}

pub fn entry(title: &str) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title(title).build();
    clear_error_on_edit(&row);
    row
}

/// The title tells what is wrong until the text changes.
pub fn say_wrong(row: &impl IsA<adw::EntryRow>, text: &str) {
    let row = row.upcast_ref::<adw::EntryRow>();
    row.add_css_class("error");
    row.set_title(text);
    row.grab_focus();
}

fn clear_error_on_edit(row: &adw::EntryRow) {
    let title = row.title();
    row.connect_changed(move |row| {
        if row.has_css_class("error") {
            row.remove_css_class("error");
            row.set_title(&title);
        }
    });
}

/// Once the page is on the screen.
pub fn focus(row: &impl IsA<gtk::Widget>) {
    let row = row.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(row) = row.upgrade() {
            row.grab_focus();
        }
    });
}
