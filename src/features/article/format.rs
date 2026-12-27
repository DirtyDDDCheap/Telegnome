//! The formatting of words in an article: the keys, and the buttons above the format menu.

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::enums::TextEntityType as Entity;

use crate::components::composer::format::edit_link;
use crate::components::composer::rich_text::{RichText, Style};

pub enum Look {
    Icon(&'static str),
    Markup(&'static str),
}

pub struct Command {
    pub label: fn() -> String,
    pub look: Look,
    /// Those of the message box, where it has the same.
    pub accel: Option<&'static str>,
    /// `None` clears the formatting.
    pub style: Option<Style>,
}

pub const COMMANDS: &[Command] = &[
    Command {
        label: || gettext("Bold"),
        look: Look::Icon("format-text-bold-symbolic"),
        accel: Some("<Control>b"),
        style: Some(Style::Entity(Entity::Bold)),
    },
    Command {
        label: || gettext("Italic"),
        look: Look::Icon("format-text-italic-symbolic"),
        accel: Some("<Control>i"),
        style: Some(Style::Entity(Entity::Italic)),
    },
    Command {
        label: || gettext("Underline"),
        look: Look::Icon("format-text-underline-symbolic"),
        accel: Some("<Control><Shift>u"),
        style: Some(Style::Entity(Entity::Underline)),
    },
    Command {
        label: || gettext("Strikethrough"),
        look: Look::Icon("format-text-strikethrough-symbolic"),
        accel: Some("<Control><Shift>x"),
        style: Some(Style::Entity(Entity::Strikethrough)),
    },
    Command {
        label: || gettext("Monospace"),
        look: Look::Icon("ggram-code-symbolic"),
        accel: Some("<Control><Shift>k"),
        style: Some(Style::Entity(Entity::Code)),
    },
    Command {
        label: || gettext("Spoiler"),
        look: Look::Icon("ggram-eye-symbolic"),
        accel: Some("<Control><Shift>p"),
        style: Some(Style::Entity(Entity::Spoiler)),
    },
    Command {
        label: || gettext("Highlight"),
        look: Look::Icon("ggram-highlight-symbolic"),
        accel: None,
        style: Some(Style::Marked),
    },
    Command {
        label: || gettext("Subscript"),
        look: Look::Markup("x<sub>2</sub>"),
        accel: None,
        style: Some(Style::Subscript),
    },
    Command {
        label: || gettext("Superscript"),
        look: Look::Markup("x<sup>2</sup>"),
        accel: None,
        style: Some(Style::Superscript),
    },
    Command {
        label: || gettext("Clear Formatting"),
        look: Look::Icon("ggram-close-symbolic"),
        accel: Some("<Control>backslash"),
        style: None,
    },
];

pub fn run(text: &RichText, style: Option<&Style>) {
    match style {
        Some(style) => text.toggle_style(style),
        None => text.clear_formatting(),
    }
}

/// `None` for a combination that isn't one of these.
fn command_for(trigger: &str) -> Option<&'static Command> {
    COMMANDS
        .iter()
        .find(|command| command.accel == Some(trigger))
}

/// The keys for `view`. `before` runs ahead of each change.
pub fn install_keys(view: &gtk::TextView, text: &RichText, before: impl Fn() + Clone + 'static) {
    let shortcuts = gtk::ShortcutController::new();
    // Some of the keys mean something else to a text view or an input method.
    shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
    for accel in COMMANDS.iter().filter_map(|command| command.accel) {
        let (text, before) = (text.clone(), before.clone());
        let action = gtk::CallbackAction::new(move |_, _| {
            if let Some(command) = command_for(accel) {
                before();
                run(&text, command.style.as_ref());
            }
            glib::Propagation::Stop
        });
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(accel),
            Some(action),
        ));
    }
    let (weak, text) = (view.downgrade(), text.clone());
    let link = gtk::CallbackAction::new(move |_, _| {
        if let Some(view) = weak.upgrade() {
            before();
            edit_link(&view, &text);
        }
        glib::Propagation::Stop
    });
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>u"),
        Some(link),
    ));
    view.add_controller(shortcuts);
}

/// In a table Tab goes on to the next cell, and a cell is one paragraph.
pub fn install_on_cell(view: &gtk::TextView, text: &RichText) {
    install_keys(view, text, || {});
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|_, key, _, state| {
        let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
        (is_enter && !state.contains(gdk::ModifierType::SHIFT_MASK)).into()
    });
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    view.add_controller(keys);
}
