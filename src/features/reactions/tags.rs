//! Tags: what reactions are in Saved Messages. Each can have a name, and messages can be looked
//! up by them.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::ReactionType;
use tdlib_rs::functions;
use tdlib_rs::types::SavedMessagesTag;

use super::Symbol;
use crate::components::custom_emoji::CustomEmoji;
use crate::components::widgets::{MenuEntry, MenuParts, fill_menu, popup_menu};
use crate::features::picker::scroll_by_wheel;
use crate::libs::emoji::as_picture;
use crate::libs::tdlib::{self, call};

const MAX_NAME: i32 = 12;
const CHIP_EMOJI: i32 = 18;

/// What the menu of a tag does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Filter,
    Name,
    Remove,
}

/// The menu of a tag. The one of a message can also be taken off it and searched by.
pub fn popup(
    parent: &gtk::Widget,
    (x, y): (f64, f64),
    has_name: bool,
    choices: &[Choice],
    on_choice: impl Fn(Choice) + Clone + 'static,
) {
    let name = if has_name {
        gettext("Edit Name")
    } else {
        gettext("Add Name")
    };
    let (mut entries, actions) = (Vec::new(), gio::SimpleActionGroup::new());
    for &choice in choices {
        let (label, action, id) = match choice {
            Choice::Filter => (gettext("Filter by Tag"), "tag.filter", "filter"),
            Choice::Name => (name.clone(), "tag.name", "name"),
            Choice::Remove => (gettext("Remove Tag"), "tag.delete", "delete"),
        };
        entries.push(MenuEntry {
            label,
            action,
            target: None,
        });
        let (choose, action) = (on_choice.clone(), gio::SimpleAction::new(id, None));
        action.connect_activate(move |_, _| choose(choice));
        actions.add_action(&action);
    }
    let menu = gio::Menu::new();
    fill_menu(&menu, &entries);
    popup_menu(Some(parent), &menu, x, y, &|menu: &MenuParts| {
        menu.popover.insert_action_group("tag", Some(&actions));
    });
}

/// Asks for the name of a tag. An empty one takes it away.
pub fn ask_name(
    parent: &impl IsA<gtk::Widget>,
    symbol: Symbol,
    current: &str,
    on_error: impl Fn(String) + Clone + 'static,
) {
    let entry = gtk::Entry::builder()
        .text(current)
        .placeholder_text(gettext("Label…"))
        .max_length(MAX_NAME)
        .activates_default(true)
        .build();
    let heading = if current.is_empty() {
        gettext("Add Name")
    } else {
        gettext("Edit Name")
    };
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(gettext("You can label your emoji tag with a text name."))
        .extra_child(&entry)
        .default_response("save")
        .close_response("cancel")
        .build();
    let (cancel, save) = (gettext("_Cancel"), gettext("_Save"));
    dialog.add_responses(&[("cancel", &cancel), ("save", &save)]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    let (typed, old) = (entry.clone(), current.to_owned());
    dialog.connect_response(Some("save"), move |_, _| {
        let name = typed.text().trim().to_owned();
        if name == old {
            return;
        }
        let tag = symbol.clone().into_type();
        let on_error = on_error.clone();
        relm4::spawn_local(async move {
            let request = functions::set_saved_messages_tag_label(tag, name, tdlib::client_id());
            if let Err(error) = call(request).await {
                on_error(error.to_string());
            }
        });
    });
    dialog.present(Some(parent));
    entry.grab_focus();
}

type OnPick = Rc<dyn Fn(Option<ReactionType>)>;

/// The tags of Saved Messages in one line, of which one can be picked.
pub struct Strip {
    pub root: gtk::ScrolledWindow,
    list: gtk::Box,
    pictures: RefCell<Vec<CustomEmoji>>,
    on_pick: OnPick,
    on_error: Rc<dyn Fn(String)>,
}

impl Strip {
    pub fn new(
        on_pick: impl Fn(Option<ReactionType>) + 'static,
        on_error: impl Fn(String) + 'static,
    ) -> Self {
        let list = gtk::Box::builder().spacing(6).build();
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .css_classes(["tag-strip"])
            .child(&list)
            .visible(false)
            .build();
        scroll_by_wheel(&root);
        Self {
            root,
            list,
            pictures: RefCell::default(),
            on_pick: Rc::new(on_pick),
            on_error: Rc::new(on_error),
        }
    }

    /// Hidden without tags.
    pub fn show(&self, tags: &[SavedMessagesTag], picked: Option<&ReactionType>) {
        while let Some(chip) = self.list.first_child() {
            self.list.remove(&chip);
        }
        for picture in self.pictures.take() {
            picture.clear();
        }
        for tag in tags {
            if let Some(symbol) = Symbol::of(&tag.tag) {
                let is_picked = picked == Some(&tag.tag);
                self.list.append(&self.chip(tag, symbol, is_picked));
            }
        }
        self.root.set_visible(self.list.first_child().is_some());
    }

    fn chip(&self, tag: &SavedMessagesTag, symbol: Symbol, is_picked: bool) -> gtk::ToggleButton {
        let content = gtk::Box::builder().spacing(5).build();
        let mut parts = Vec::new();
        match &symbol {
            Symbol::Emoji(emoji) => parts.push(as_picture(emoji)),
            Symbol::Custom(id) => {
                let picture = CustomEmoji::new(CHIP_EMOJI);
                picture.show(*id);
                content.append(picture.root());
                self.pictures.borrow_mut().push(picture);
            }
        }
        if !tag.label.is_empty() {
            parts.push(tag.label.clone());
        }
        if tag.count > 0 {
            parts.push(tag.count.to_string());
        }
        let text = parts.join(" ");
        content.append(&gtk::Label::new(Some(&text)));
        let chip = gtk::ToggleButton::builder()
            .css_classes(["tag-chip"])
            .active(is_picked)
            .child(&content)
            .build();
        chip.update_property(&[gtk::accessible::Property::Label(&text)]);

        let (on_pick, kind) = (self.on_pick.clone(), tag.tag.clone());
        chip.connect_clicked(move |chip| on_pick(chip.is_active().then(|| kind.clone())));
        let (name, on_error) = (tag.label.clone(), self.on_error.clone());
        on_menu(&chip, move |parent, point| {
            let (host, symbol) = (parent.clone(), symbol.clone());
            let (shown, on_error) = (name.clone(), on_error.clone());
            popup(
                parent,
                point,
                !name.is_empty(),
                &[Choice::Name],
                move |_| {
                    let on_error = on_error.clone();
                    ask_name(&host, symbol.clone(), &shown, move |error| on_error(error));
                },
            );
        });
        chip
    }
}

/// A right click, or a long press on a touchscreen.
fn on_menu(widget: &gtk::ToggleButton, open: impl Fn(&gtk::Widget, (f64, f64)) + Clone + 'static) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let show = open.clone();
    click.connect_pressed(move |click, _, x, y| {
        click.set_state(gtk::EventSequenceState::Claimed);
        if let Some(widget) = click.widget() {
            show(&widget, (x, y));
        }
    });
    widget.add_controller(click);
    let press = gtk::GestureLongPress::builder().touch_only(true).build();
    press.connect_pressed(move |press, x, y| {
        press.set_state(gtk::EventSequenceState::Claimed);
        if let Some(widget) = press.widget() {
            open(&widget, (x, y));
        }
    });
    widget.add_controller(press);
}

/// Tells what the menu of a pill in a message does, through the actions of the chat.
pub(super) fn popup_of_pill(
    parent: &gtk::Widget,
    point: (f64, f64),
    target: glib::Variant,
    has_name: bool,
) {
    let host = parent.downgrade();
    let choices = [Choice::Filter, Choice::Name, Choice::Remove];
    popup(parent, point, has_name, &choices, move |choice| {
        let action = match choice {
            Choice::Filter => super::FILTER_ACTION,
            Choice::Name => super::NAME_ACTION,
            Choice::Remove => super::TOGGLE_ACTION,
        };
        if let Some(host) = host.upgrade() {
            let _ = host.activate_action(action, Some(&target));
        }
    });
}
