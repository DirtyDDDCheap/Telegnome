//! A line of a menu that opens more beside it, while the pointer is on either of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, glib};

use super::widgets::{menu_button, menu_icon, menu_item, popup_card};

const MAX_HEIGHT: i32 = 340;
const CHECK: &str = "ggram-check-symbolic";
/// Time to move the pointer from the line over to what it opened.
const CLOSE_DELAY: Duration = Duration::from_millis(300);
/// How far the first and the last line are from the ends of their cards (`menu.css`).
const ABOVE_FIRST: i32 = 12;
const BELOW_LAST: i32 = 18;

/// What is level with the line.
#[derive(Clone, Copy, PartialEq)]
pub enum Level {
    First,
    Last,
}

/// What a submenu shows.
pub struct Lines {
    pub list: gtk::Box,
    pub scrolled: gtk::ScrolledWindow,
    /// The menu around everything, which closes with a pick.
    pub menu: gtk::Popover,
}

impl Lines {
    pub fn add(&self, label: &str, action: &str, target: Option<&glib::Variant>) -> gtk::Button {
        let button = menu_button(&self.menu, label, menu_icon(action), action, target);
        self.list.append(&button);
        button
    }

    /// A line that opens more, for [`attach`].
    pub fn add_plain(&self, label: &str, icon: &str) -> gtk::Button {
        let (button, _) = menu_item(label, Some(icon));
        self.list.append(&button);
        button
    }

    /// One of several, with a check mark on the one in use. The menu closes with it.
    pub fn add_choice(
        &self,
        label: &str,
        is_current: bool,
        on_pick: impl Fn() + 'static,
    ) -> gtk::Button {
        let (button, _) = menu_item(label, is_current.then_some(CHECK));
        if is_current {
            let state = gettext("Selected");
            button.update_property(&[gtk::accessible::Property::Description(&state)]);
        }
        let menu = self.menu.downgrade();
        button.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            on_pick();
        });
        self.list.append(&button);
        button
    }

    /// Only says something.
    pub fn add_notice(&self, text: &str) {
        self.list.append(&notice(text));
    }

    /// Between two groups of lines; never first or twice.
    pub fn separate(&self) {
        let last = self.list.last_child();
        if last.is_some_and(|last| !last.is::<gtk::Separator>()) {
            self.list
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }

    /// Takes a separator away that nothing followed.
    pub fn end(&self) {
        if let Some(last) = self.list.last_child()
            && last.is::<gtk::Separator>()
        {
            self.list.remove(&last);
        }
    }
}

/// A line that only says something.
pub fn notice(text: &str) -> gtk::Button {
    let (button, label) = menu_item(text, None);
    if let Some(icon) = label.prev_sibling() {
        icon.set_visible(false);
    }
    button.set_sensitive(false);
    button
}

pub fn set_icon(line: &gtk::Button, name: &str) {
    let content = line.child();
    if let Some(icon) =
        content.and_then(|content| content.first_child().and_downcast::<gtk::Image>())
    {
        icon.set_icon_name(Some(name));
    }
}

/// In place of the icon, with a label that can't get too wide.
pub fn set_picture(line: &gtk::Button, picture: &impl IsA<gtk::Widget>, max_chars: i32) {
    let Some(content) = line.child().and_downcast::<gtk::Box>() else {
        return;
    };
    if let Some(icon) = content.first_child() {
        content.remove(&icon);
    }
    content.prepend(picture);
    limit_width(line, max_chars);
}

pub fn limit_width(line: &gtk::Button, max_chars: i32) {
    let label = line.child().and_then(|content| content.last_child());
    if let Some(label) = label.and_downcast::<gtk::Label>() {
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(max_chars);
    }
}

/// The line of an open menu that does `action`.
pub fn line_of(items: &gtk::Box, action: &str) -> Option<gtk::Button> {
    std::iter::successors(items.first_child(), |item| item.next_sibling())
        .filter_map(|item| item.downcast::<gtk::Button>().ok())
        .find(|button| button.action_name().is_some_and(|name| name == action))
}

/// Puts a line that only opens more in place of the one that does `action`, for [`attach`].
pub fn plain_line_of(items: &gtk::Box, action: &str) -> Option<gtk::Button> {
    let line = line_of(items, action)?;
    let label = line.child()?.last_child().and_downcast::<gtk::Label>()?;
    let (plain, _) = menu_item(&label.label(), menu_icon(action));
    items.insert_child_after(&plain, Some(&line));
    items.remove(&line);
    Some(plain)
}

/// The lines of a submenu as a menu of their own.
pub fn popup(parent: &gtk::Widget, fill: impl FnOnce(&Lines)) {
    let (list, scrolled) = lines_box();
    popup_card(parent, (0.0, 0.0), &scrolled.clone(), |menu| {
        fill(&Lines {
            list,
            scrolled,
            menu: menu.clone(),
        });
    });
}

fn lines_box() -> (gtk::Box, gtk::ScrolledWindow) {
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["menu-lines"])
        .build();
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_height(MAX_HEIGHT)
        .child(&list)
        .build();
    (list, scrolled)
}

/// `line` is an item of an open menu, or of another submenu. What it opens is made by `fill` when
/// it first opens. A line with an action still does it on a click.
pub fn attach(line: &gtk::Button, level: Level, fill: impl FnOnce(&Lines) + 'static) {
    let (Some(items), Some(menu)) = (line.parent().and_downcast::<gtk::Box>(), menu_around(line))
    else {
        return;
    };
    show_arrow(line);
    // The submenu hangs on it: a button would take the clicks on what hangs on itself.
    let holder = gtk::Box::default();
    items.insert_child_after(&holder, Some(line));
    items.remove(line);
    line.set_hexpand(true);
    holder.append(line);

    let (list, scrolled) = lines_box();
    let card = gtk::Box::builder()
        .css_classes(["menu-card", "menu-items"])
        .build();
    card.append(&scrolled);
    // The menu around it holds the grab and closes both.
    let submenu = gtk::Popover::builder()
        .child(&card)
        .has_arrow(false)
        .autohide(false)
        .position(gtk::PositionType::Right)
        .css_classes(["message-menu"])
        .build();
    match level {
        Level::First => {
            submenu.set_valign(gtk::Align::Start);
            submenu.set_offset(0, -ABOVE_FIRST);
        }
        Level::Last => {
            submenu.set_valign(gtk::Align::End);
            submenu.set_offset(0, BELOW_LAST);
        }
    }
    submenu.set_parent(&holder);
    let shown = line.downgrade();
    submenu.connect_visible_notify(move |submenu| {
        let Some(line) = shown.upgrade() else {
            return;
        };
        if submenu.is_visible() {
            line.add_css_class("open");
        } else {
            line.remove_css_class("open");
        }
    });
    line.update_property(&[gtk::accessible::Property::HasPopup(true)]);

    let fill = RefCell::new(Some(fill));
    let (weak, menu) = (submenu.downgrade(), menu.downgrade());
    let (weak_list, weak_scrolled) = (list.downgrade(), scrolled.downgrade());
    let open: Rc<dyn Fn()> = Rc::new(move || {
        let (Some(submenu), Some(menu)) = (weak.upgrade(), menu.upgrade()) else {
            return;
        };
        if let Some(fill) = fill.take()
            && let (Some(list), Some(scrolled)) = (weak_list.upgrade(), weak_scrolled.upgrade())
        {
            fill(&Lines {
                list,
                scrolled,
                menu,
            });
        }
        submenu.popup();
    });
    open_on_hover(line, &items, &submenu, &card, open.clone());
    open_on_keys(line, &submenu, &list, open);
}

/// The outermost one: a submenu closes with it.
fn menu_around(line: &gtk::Button) -> Option<gtk::Popover> {
    std::iter::successors(line.parent(), |widget| widget.parent())
        .filter_map(|widget| widget.downcast::<gtk::Popover>().ok())
        .filter(|popover| popover.has_css_class("message-menu"))
        .last()
}

fn show_arrow(line: &gtk::Button) {
    let Some(content) = line.child().and_downcast::<gtk::Box>() else {
        return;
    };
    let children = std::iter::successors(content.first_child(), |child| child.next_sibling());
    for label in children.filter_map(|child| child.downcast::<gtk::Label>().ok()) {
        label.set_hexpand(true);
    }
    content.append(
        &gtk::Image::builder()
            .icon_name("ggram-forward-arrow-symbolic")
            .pixel_size(14)
            .build(),
    );
}

fn open_on_hover(
    line: &gtk::Button,
    items: &gtk::Box,
    submenu: &gtk::Popover,
    card: &gtk::Box,
    open: Rc<dyn Fn()>,
) {
    let on_line = gtk::EventControllerMotion::new();
    on_line.connect_enter(move |_, _, _| open());
    line.add_controller(on_line.clone());
    let on_card = gtk::EventControllerMotion::new();
    card.add_controller(on_card.clone());

    let on_items = gtk::EventControllerMotion::new();
    let (closing, is_waiting) = (submenu.downgrade(), Rc::new(Cell::new(false)));
    on_items.connect_motion(move |_, _, _| {
        if on_line.contains_pointer() || is_waiting.replace(true) {
            return;
        }
        let (on_line, on_card) = (on_line.clone(), on_card.clone());
        let (closing, is_waiting) = (closing.clone(), is_waiting.clone());
        glib::timeout_add_local_once(CLOSE_DELAY, move || {
            is_waiting.set(false);
            if !on_line.contains_pointer()
                && !on_card.contains_pointer()
                && let Some(submenu) = closing.upgrade()
            {
                submenu.popdown();
            }
        });
    });
    items.add_controller(on_items);
}

fn open_on_keys(line: &gtk::Button, submenu: &gtk::Popover, list: &gtk::Box, open: Rc<dyn Fn()>) {
    let list = list.downgrade();
    let enter = Rc::new(move || {
        open();
        if let Some(list) = list.upgrade() {
            list.child_focus(gtk::DirectionType::TabForward);
        }
    });
    if line.action_name().is_none() {
        let enter = enter.clone();
        line.connect_clicked(move |_| enter());
    }
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gdk::Key::Right {
            return glib::Propagation::Proceed;
        }
        enter();
        glib::Propagation::Stop
    });
    line.add_controller(keys);

    let keys = gtk::EventControllerKey::new();
    // Bubbles, so that of several open ones the innermost closes.
    let (closing, line) = (submenu.downgrade(), line.downgrade());
    keys.connect_key_pressed(move |_, key, _, _| {
        if !matches!(key, gdk::Key::Left | gdk::Key::Escape) {
            return glib::Propagation::Proceed;
        }
        if let (Some(submenu), Some(line)) = (closing.upgrade(), line.upgrade()) {
            line.grab_focus();
            submenu.popdown();
        }
        glib::Propagation::Stop
    });
    submenu.add_controller(keys);
}
