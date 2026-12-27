//! Picking languages: one to translate to, or those that need no translation.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;

use super::languages::{self, Language};
use super::{kept_languages, language_code};
use crate::components::widgets::leave_search;
use crate::modules::preferences;

const WIDTH: i32 = 380;
const HEIGHT: i32 = 560;

/// The language that messages are translated to.
pub fn pick_target(parent: &impl IsA<gtk::Widget>, on_pick: impl Fn() + 'static) {
    let current = language_code();
    let on_pick = Rc::new(on_pick);
    present(parent, &gettext("Translate to"), move |language, dialog| {
        let row = adw::ActionRow::builder()
            .title(&language.name)
            .activatable(true)
            .build();
        if language.code == current {
            row.add_suffix(&gtk::Image::from_icon_name("ggram-check-symbolic"));
        }
        let (code, dialog, on_pick) = (language.code, dialog.downgrade(), on_pick.clone());
        row.connect_activated(move |_| {
            preferences::update(|preferences| preferences.translate_to = code.to_owned());
            on_pick();
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        row
    });
}

/// The languages that chats are never offered to be translated from.
pub fn pick_kept(parent: &impl IsA<gtk::Widget>, on_change: impl Fn() + 'static) {
    let kept = Rc::new(RefCell::new(kept_languages()));
    let on_change = Rc::new(on_change);
    present(parent, &gettext("Do Not Translate"), move |language, _| {
        let check = gtk::CheckButton::builder()
            .active(kept.borrow().iter().any(|code| code == language.code))
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .title(&language.name)
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        let (code, kept, on_change) = (language.code, kept.clone(), on_change.clone());
        check.connect_toggled(move |check| {
            let mut kept = kept.borrow_mut();
            kept.retain(|other| other != code);
            if check.is_active() {
                kept.push(code.to_owned());
            }
            preferences::update(|preferences| preferences.kept_languages = Some(kept.clone()));
            drop(kept);
            on_change();
        });
        row
    });
}

fn present(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    row_of: impl Fn(&Language, &adw::Dialog) -> adw::ActionRow,
) {
    let list = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .valign(gtk::Align::Start)
        .build();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search"))
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(6)
        .build();
    let content = adw::Clamp::builder()
        .child(&list)
        .margin_top(6)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let view = adw::ToolbarView::builder()
        .content(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&content)
                .build(),
        )
        .build();
    view.add_top_bar(&adw::HeaderBar::new());
    view.add_top_bar(&search);
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&view)
        .build();
    for language in languages::all() {
        list.append(&row_of(&language, &dialog));
    }

    let entry = search.downgrade();
    list.set_filter_func(move |row| {
        let query = entry.upgrade().map(|entry| entry.text().to_lowercase());
        let title = row
            .downcast_ref::<adw::ActionRow>()
            .map(|row| row.title().to_lowercase());
        title
            .zip(query)
            .is_none_or(|(title, query)| title.contains(query.trim()))
    });
    search.connect_stop_search(leave_search);
    search.connect_search_changed(move |_| list.invalidate_filter());
    dialog.present(Some(parent));
}
