//! The keys that work wherever the focus is, as in Telegram for macOS: they belong to the open
//! chat, and to the chat list while none is open.

use std::cell::Cell;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{Sender, adw, gtk};

use super::AppMsg;
use crate::components::glide::Step;
use crate::components::message_bubble::text_selection;
use crate::features::chat::{ChatPageMsg, Shown};
use crate::features::lock;
use crate::features::sidebar::{RowKey, SelectDirection, SidebarMsg, recent_switcher};
use crate::libs::keyboard_layout::latin;

pub struct Keys {
    pub chat_page: gtk::Widget,
    pub shown: Rc<Cell<Shown>>,
    pub chat: Sender<ChatPageMsg>,
    /// `None` in the window of a single chat.
    pub main: Option<Main>,
}

/// What only the main window has.
pub struct Main {
    pub split_view: adw::OverlaySplitView,
    pub settings: gtk::Widget,
    pub search_entry: gtk::SearchEntry,
    pub app: Sender<AppMsg>,
    pub sidebar: Sender<SidebarMsg>,
}

/// What the keys work on.
#[derive(Clone, Copy, PartialEq)]
enum Ground {
    List,
    Chat,
    /// A page over the chat or the settings: only the way back is the same everywhere.
    Page,
    Other,
}

pub fn install(window: &adw::ApplicationWindow, keys: Keys) {
    let controller = gtk::EventControllerKey::new();
    // Before the focused widget, or a row of a list would take the arrows.
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    let app = keys.main.as_ref().map(|main| main.app.clone());
    controller.connect_key_released(move |_, key, _, _| {
        // A quick tap ends before the switcher has the focus.
        if let Some(app) = app.as_ref().filter(|_| recent_switcher::is_control(key)) {
            app.emit(AppMsg::PickRecentChat);
        }
    });
    let weak = window.downgrade();
    controller.connect_key_pressed(move |_, key, keycode, state| {
        let key = latin_shortcut(key, keycode, state);
        let is_taken = weak.upgrade().is_some_and(|window| {
            !lock::is_locked()
                && window.visible_dialog().is_none()
                && keys.press(
                    &window,
                    key,
                    state & gtk::accelerator_get_default_mod_mask(),
                )
        });
        if is_taken {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(controller);
}

impl Keys {
    fn ground(&self) -> Ground {
        let main = self.main.as_ref();
        let is_list_over = main
            .is_some_and(|main| main.split_view.is_collapsed() && main.split_view.shows_sidebar());
        if main.is_some_and(|main| main.settings.is_mapped()) && !is_list_over {
            return Ground::Page;
        }
        let shown = if is_list_over {
            Shown::Nothing
        } else if self.chat_page.is_mapped() {
            self.shown.get()
        } else {
            return Ground::Other;
        };
        match shown {
            Shown::Chat => Ground::Chat,
            Shown::Profile => Ground::Page,
            Shown::Nothing if main.is_some_and(|main| main.search_entry.is_mapped()) => {
                Ground::List
            }
            Shown::Nothing | Shown::Results => Ground::Other,
        }
    }

    /// Whether the key is used up.
    fn press(
        &self,
        window: &adw::ApplicationWindow,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> bool {
        let focus = gtk::prelude::GtkWindowExt::focus(window);
        // First: the message field has the focus while a part of a message is selected.
        if is_copy(key, state) && self.chat_page.is_mapped() {
            return text_selection::copy(focus.as_ref());
        }
        if focus.as_ref().is_some_and(|focus| needs(focus, key)) {
            return false;
        }
        let typed = key.to_unicode().filter(|typed| typed.is_alphanumeric());
        let is_plain = state.is_empty();
        let ground = self.ground();
        if let Some(typed) = typed.filter(|_| (state - gdk::ModifierType::SHIFT_MASK).is_empty()) {
            match ground {
                Ground::List => self.tell_list(SidebarMsg::TypeSearch(typed)),
                Ground::Chat => self.chat.emit(ChatPageMsg::Type(typed)),
                Ground::Page | Ground::Other => return false,
            }
            return true;
        }
        if is_paste(key, state) && ground == Ground::Chat {
            self.chat.emit(ChatPageMsg::Paste);
            return true;
        }
        if !is_plain {
            return false;
        }

        let stroke = Stroke::of(key);
        match (ground, stroke) {
            (Ground::List, Some(Stroke::Move(Step::LineUp))) => {
                self.highlight(SelectDirection::Previous)
            }
            (Ground::List, Some(Stroke::Move(Step::LineDown))) => {
                self.highlight(SelectDirection::Next)
            }
            (Ground::List, Some(Stroke::Open)) if focus.as_ref().is_some_and(is_in_chat_list) => {
                self.tell_list(SidebarMsg::Key(RowKey::OpenHighlighted));
            }
            (Ground::Chat, Some(Stroke::Move(step))) => self.chat.emit(ChatPageMsg::Step(step)),
            (Ground::Chat, Some(Stroke::Right)) => self.chat.emit(ChatPageMsg::OpenProfile),
            // Elsewhere it goes on to the next button, as people who can't use a mouse need it.
            (Ground::Chat, Some(Stroke::Write))
                if focus
                    .as_ref()
                    .is_none_or(|focus| is_in_chat_list(focus) || is_in(focus, "messages")) =>
            {
                self.chat.emit(ChatPageMsg::FocusComposer);
            }
            (Ground::Chat | Ground::Page, Some(Stroke::Left)) => match &self.main {
                Some(main) => main.app.emit(AppMsg::StepBack),
                // It must not close the window.
                None => self.chat.emit(ChatPageMsg::Back),
            },
            _ => return false,
        }
        true
    }

    fn highlight(&self, direction: SelectDirection) {
        self.tell_list(SidebarMsg::Key(RowKey::Highlight(direction)));
    }

    fn tell_list(&self, msg: SidebarMsg) {
        if let Some(main) = &self.main {
            main.sidebar.emit(msg);
        }
    }
}

/// Only with Ctrl: a letter alone is typed into the message.
fn latin_shortcut(key: gdk::Key, keycode: u32, state: gdk::ModifierType) -> gdk::Key {
    if state.contains(gdk::ModifierType::CONTROL_MASK) {
        latin(key, keycode)
    } else {
        key
    }
}

fn is_copy(key: gdk::Key, state: gdk::ModifierType) -> bool {
    match state {
        gdk::ModifierType::CONTROL_MASK => matches!(key.to_lower(), gdk::Key::c | gdk::Key::Insert),
        _ => false,
    }
}

fn is_paste(key: gdk::Key, state: gdk::ModifierType) -> bool {
    match state {
        gdk::ModifierType::CONTROL_MASK => key.to_lower() == gdk::Key::v,
        gdk::ModifierType::SHIFT_MASK => key == gdk::Key::Insert,
        _ => false,
    }
}

enum Stroke {
    Move(Step),
    Left,
    Right,
    Open,
    Write,
}

impl Stroke {
    fn of(key: gdk::Key) -> Option<Self> {
        Some(match key {
            gdk::Key::Left | gdk::Key::KP_Left => Stroke::Left,
            gdk::Key::Right | gdk::Key::KP_Right => Stroke::Right,
            gdk::Key::Return | gdk::Key::KP_Enter => Stroke::Open,
            gdk::Key::Tab => Stroke::Write,
            key => Stroke::Move(Step::of(key)?),
        })
    }
}

/// Whether the focused widget has its own use for the key.
fn needs(focus: &gtk::Widget, key: gdk::Key) -> bool {
    let is_vertical = Step::of(key).is_some();
    let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
    std::iter::successors(Some(focus.clone()), |widget| widget.parent()).any(|widget| {
        let is_list = widget.is::<gtk::ListBox>()
            || (widget.is::<gtk::ListView>()
                && !widget.has_css_class("chat-list")
                && !widget.has_css_class("messages"));
        let is_label = widget
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.is_selectable());
        widget.is::<gtk::Text>()
            || widget.is::<gtk::TextView>()
            || widget.is::<gtk::Popover>()
            || widget.is::<gtk::Range>()
            || widget.is::<gtk::Calendar>()
            || widget.is::<gtk::GridView>()
            || widget.is::<gtk::FlowBox>()
            || widget.is::<adw::ToggleGroup>()
            || widget.has_css_class("viewer")
            || widget.has_css_class("sidebar-handle")
            || is_label
            || (is_list && (is_vertical || is_enter))
            || (is_enter && widget.is::<gtk::Button>())
    })
}

fn is_in(focus: &gtk::Widget, class: &str) -> bool {
    std::iter::successors(Some(focus.clone()), |widget| widget.parent())
        .any(|widget| widget.has_css_class(class))
}

fn is_in_chat_list(focus: &gtk::Widget) -> bool {
    is_in(focus, "chat-list")
}
