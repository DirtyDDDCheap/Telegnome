//! The dialog for a formula in LaTeX, with what it looks like.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;

use super::cell::apply_dialog;
use crate::components::page;
use crate::components::widgets::ask_before_discarding;

/// With `is_block` there is the choice between a line of its own and a place in the text.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    expression: &str,
    is_block: Option<bool>,
    on_apply: impl Fn(String, bool) + 'static,
) {
    let source = adw::EntryRow::builder()
        .title("LaTeX")
        .text(expression)
        .css_classes(["monospace"])
        .build();
    let own_line = adw::SwitchRow::builder()
        .title(gettext("On a Separate Line"))
        .active(is_block.unwrap_or(true))
        .visible(is_block.is_some())
        .build();
    let group = adw::PreferencesGroup::new();
    group.add(&source);
    group.add(&own_line);
    let result = adw::Bin::builder()
        .css_classes(["rich-message", "article-formula"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .vexpand(true)
        .height_request(96)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    content.append(&result);
    content.append(&group);

    let (typed, place) = (source.clone(), own_line.clone());
    let (dialog, apply) = apply_dialog(&gettext("Formula"), &content, 440, move || {
        on_apply(typed.text().trim().to_owned(), place.is_active());
    });
    let show = move |source: &adw::EntryRow| {
        let text = source.text();
        let is_valid = page::formula::is_valid(text.trim());
        apply.set_sensitive(is_valid);
        result.set_child(Some(&if is_valid {
            page::math(text.trim())
        } else {
            let hint = if text.trim().is_empty() {
                gettext("Preview will appear here")
            } else {
                gettext("Invalid formula")
            };
            let hint = gtk::Label::builder()
                .label(hint)
                .css_classes(["dim-label"])
                .build();
            hint.upcast()
        }));
    };
    show(&source);
    source.connect_changed(show);
    dialog.set_focus(Some(&source));
    let (first, is_own_line) = (source.text(), own_line.is_active());
    ask_before_discarding(&dialog, move || {
        source.text() != first || own_line.is_active() != is_own_line
    });
    dialog.present(Some(parent));
}
