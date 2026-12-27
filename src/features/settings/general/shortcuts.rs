//! The list of keyboard shortcuts, each of which opens a question for its new keys.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

use crate::components::widgets::{confirm, icon_button};
use crate::libs::keyboard_layout;
use crate::modules::shortcuts::{self, Paused};

#[derive(Clone)]
struct List {
    group: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<adw::ActionRow>>>,
}

pub fn page() -> adw::PreferencesPage {
    let list = List {
        group: adw::PreferencesGroup::builder()
            .description(gettext(
                "Click a shortcut to give it other keys. They are the same keys in every keyboard layout.",
            ))
            .build(),
        rows: Rc::default(),
    };
    list.show();

    let reset = adw::ButtonRow::builder()
        .title(gettext("Reset All Shortcuts"))
        .css_classes(["button", "destructive-action"])
        .build();
    let shown = list.clone();
    reset.connect_activated(move |row| {
        let shown = shown.clone();
        confirm(
            row,
            &gettext("Reset All Shortcuts?"),
            &gettext("All shortcuts get their original keys back."),
            &gettext("_Reset"),
            move || {
                shortcuts::reset_all();
                shown.show();
            },
        );
    });
    let last = adw::PreferencesGroup::new();
    last.add(&reset);

    let page = adw::PreferencesPage::new();
    page.add(&list.group);
    page.add(&last);
    page
}

impl List {
    fn show(&self) {
        for row in self.rows.take() {
            self.group.remove(&row);
        }
        for (name, title, keys) in shortcuts::all() {
            let row = self.row(name, &title, &keys);
            self.group.add(&row);
            self.rows.borrow_mut().push(row);
        }
    }

    fn row(&self, name: &'static str, title: &str, keys: &[String]) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(title)
            .activatable(true)
            .build();
        if shortcuts::is_changed(name) {
            let reset = icon_button("edit-undo-symbolic", &gettext("Reset"));
            reset.add_css_class("flat");
            reset.set_valign(gtk::Align::Center);
            let this = self.clone();
            reset.connect_clicked(move |_| {
                shortcuts::change(name, None);
                this.show();
            });
            row.add_suffix(&reset);
        }
        let label = adw::ShortcutLabel::new(&keys.join(" "));
        label.set_disabled_text(&gettext("None"));
        label.set_valign(gtk::Align::Center);
        row.add_suffix(&label);
        let this = self.clone();
        let title = title.to_owned();
        row.connect_activated(move |row| {
            let this = this.clone();
            ask(row, name, &title, move || this.show());
        });
        row
    }
}

/// Waits for the new keys. Meanwhile the shortcuts do nothing: they would come first.
fn ask(parent: &adw::ActionRow, name: &'static str, title: &str, on_changed: impl Fn() + 'static) {
    let on_changed: OnChanged = Rc::new(on_changed);
    let paused = Rc::new(shortcuts::pause());
    let status = adw::StatusPage::builder()
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .title(title)
        .description(gettext(
            "Press the new keys, Backspace for none, or Escape to keep the old ones.",
        ))
        .build();
    let view = adw::ToolbarView::builder().content(&status).build();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(400)
        .child(&view)
        .focusable(true)
        .build();

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = dialog.downgrade();
    let known = paused.clone();
    keys.connect_key_pressed(move |_, key, keycode, state| {
        let Some(dialog) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let modifiers = state & gtk::accelerator_get_default_mod_mask();
        if modifiers.is_empty() && key == gdk::Key::Escape {
            dialog.close();
            return glib::Propagation::Stop;
        }
        if modifiers.is_empty() && key == gdk::Key::BackSpace {
            finish(&dialog, name, "", &on_changed);
            return glib::Propagation::Stop;
        }
        let key = keyboard_layout::latin(key, keycode).to_lower();
        if is_modifier(key) {
            return glib::Propagation::Proceed;
        }
        match problem(key, modifiers, &known) {
            Some(problem) => status.set_description(Some(&problem)),
            None => {
                let keys = gtk::accelerator_name(key, modifiers);
                match shortcuts::taken_by(&keys, name) {
                    Some((_, other)) => ask_to_take(&dialog, name, &keys, &other, &on_changed),
                    None => finish(&dialog, name, &keys, &on_changed),
                }
            }
        }
        glib::Propagation::Stop
    });
    dialog.add_controller(keys);
    dialog.connect_closed(move |_| paused.end());
    dialog.present(Some(parent));
    dialog.grab_focus();
}

type OnChanged = Rc<dyn Fn()>;

fn finish(dialog: &adw::Dialog, name: &str, keys: &str, on_changed: &OnChanged) {
    shortcuts::change(name, Some(keys));
    dialog.close();
    on_changed();
}

fn ask_to_take(
    dialog: &adw::Dialog,
    name: &'static str,
    keys: &str,
    other: &str,
    on_changed: &OnChanged,
) {
    let label = keys_label(keys);
    let body = gettext("{keys} belongs to “{shortcut}”, which would have no keys then.")
        .replace("{keys}", &label)
        .replace("{shortcut}", other);
    let (weak, keys, on_changed) = (dialog.downgrade(), keys.to_owned(), on_changed.clone());
    confirm(
        dialog,
        &gettext("Replace the Shortcut?"),
        &body,
        &gettext("_Replace"),
        move || {
            if let Some(dialog) = weak.upgrade() {
                finish(&dialog, name, &keys, &on_changed);
            }
        },
    );
}

fn keys_label(keys: &str) -> String {
    let parsed = gtk::accelerator_parse(keys);
    parsed.map_or(String::new(), |(key, modifiers)| {
        gtk::accelerator_get_label(key, modifiers).to_string()
    })
}

/// What a message box does with these keys.
const WRITING: &[&str] = &[
    "<Control>a",
    "<Control>c",
    "<Control>v",
    "<Control>x",
    "<Control>y",
    "<Control>z",
    "<Control><Shift>z",
    "<Control>b",
    "<Control>i",
    "<Control>u",
    "<Control>backslash",
    "<Control><Shift>i",
    "<Control><Shift>k",
    "<Control><Shift>p",
    "<Control><Shift>u",
    "<Control><Shift>v",
    "<Control><Shift>x",
    "<Control>Return",
    "<Control>BackSpace",
    "<Control>Delete",
    "<Control>Left",
    "<Control>Right",
    "<Control>Up",
    "<Control>Down",
];

fn problem(key: gdk::Key, modifiers: gdk::ModifierType, paused: &Paused) -> Option<String> {
    let is_function_key = (gdk::Key::F1..=gdk::Key::F35).contains(&key);
    let has_modifier = modifiers.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK,
    );
    if !(has_modifier || is_function_key) || !gtk::accelerator_valid(key, modifiers) {
        return Some(gettext(
            "These keys are needed for writing. Add Ctrl or Alt to them.",
        ));
    }
    let keys = (key, modifiers);
    let writes = WRITING
        .iter()
        .any(|other| gtk::accelerator_parse(*other) == Some(keys));
    if writes || paused.holds(keys) {
        let taken = gettext("{keys} already does something else. Press other keys.");
        return Some(taken.replace("{keys}", &gtk::accelerator_get_label(key, modifiers)));
    }
    None
}

fn is_modifier(key: gdk::Key) -> bool {
    use gdk::Key;
    matches!(
        key,
        Key::Shift_L
            | Key::Shift_R
            | Key::Control_L
            | Key::Control_R
            | Key::Alt_L
            | Key::Alt_R
            | Key::Meta_L
            | Key::Meta_R
            | Key::Super_L
            | Key::Super_R
            | Key::ISO_Level3_Shift
            | Key::ISO_Next_Group
            | Key::Caps_Lock
    )
}
