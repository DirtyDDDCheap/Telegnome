//! What a right click offers on a sticker, a custom emoji and a saved GIF.

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::enums::InputMessageContent;
use tdlib_rs::functions;
use tdlib_rs::types::{Animation, Error, Sticker};

use super::board::Item;
use super::{Pick, content_of, favorites, input, saving, set_dialog};
use crate::components::composer::Ways;
use crate::components::custom_emoji;
use crate::components::widgets::popup_menu;
use crate::features::media::{self, save};
use crate::libs::tdlib::client_id;

const GROUP: &str = "picker";

/// How the open chat takes a sticker; `None` among the scheduled messages, which ask for the
/// time by themselves.
pub type SharedWays = Rc<Cell<Option<Ways>>>;

/// Where the menu's picker or window is, and what it does with a pick.
#[derive(Clone)]
pub struct Place {
    pub on_pick: Rc<dyn Fn(Pick)>,
    /// `None` where nothing is sent.
    pub ways: Option<SharedWays>,
    /// Before something goes out.
    pub on_leave: Rc<dyn Fn()>,
    /// The favorites, the recent stickers or the saved GIFs are others now.
    pub on_change: Rc<dyn Fn()>,
    /// The window of a set doesn't offer to open it again.
    pub is_set: bool,
}

pub(super) struct Menu {
    entries: gio::Menu,
    actions: gio::SimpleActionGroup,
}

impl Menu {
    pub(super) fn new() -> Self {
        Self {
            entries: gio::Menu::new(),
            actions: gio::SimpleActionGroup::new(),
        }
    }

    pub(super) fn add(&self, name: &str, label: String, run: impl Fn() + 'static) {
        self.entries
            .append(Some(&label), Some(&format!("{GROUP}.{name}")));
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| run());
        self.actions.add_action(&action);
    }

    pub(super) fn open(&self, widget: &gtk::Widget) {
        let (x, y) = (widget.width() / 2, widget.height() / 2);
        popup_menu(Some(widget), &self.entries, x.into(), y.into(), &|menu| {
            // The menu hangs beside the list, out of reach of the widget's own actions.
            menu.popover.insert_action_group(GROUP, Some(&self.actions));
        });
    }
}

pub fn show(item: &Item, is_recent: bool, widget: &gtk::Widget, place: &Place) {
    match item {
        Item::Emoji(..) => {}
        Item::Sticker(sticker) => show_sticker(sticker, is_recent, widget, place),
        Item::Custom(id) => {
            let (widget, place) = (widget.clone(), place.clone());
            custom_emoji::find(*id, move |sticker| {
                show_sticker(&Rc::new(sticker.clone()), false, &widget, &place);
            });
        }
        Item::Gif(gif) => show_gif(gif, widget, place),
    }
}

fn show_sticker(sticker: &Rc<Sticker>, is_recent: bool, widget: &gtk::Widget, place: &Place) {
    let menu = Menu::new();
    let is_emoji = custom_emoji::id_of(sticker).is_some();
    if !is_emoji && let Some(content) = content_of(&Item::Sticker(sticker.clone())) {
        add_sending(&menu, &content, place);
    }
    if sticker.set_id != 0 && !place.is_set {
        let label = if is_emoji {
            gettext("View Emoji Set")
        } else {
            gettext("View Sticker Set")
        };
        let (set_id, widget, place) = (sticker.set_id, widget.downgrade(), place.clone());
        menu.add("set", label, move || {
            let window = widget.upgrade().and_then(|widget| widget.root());
            let Some(window) = window else {
                return;
            };
            (place.on_leave)();
            let on_error = place.on_pick.clone();
            set_dialog::present(
                &window,
                set_id,
                Some(place.on_pick.clone()),
                Rc::new(move |error| on_error(Pick::Toast(error))),
            );
        });
    }
    if !is_emoji {
        let label = if favorites::contains(&sticker.sticker) {
            gettext("Remove from Favorites")
        } else {
            gettext("Add to Favorites")
        };
        let (file, place) = (sticker.sticker.clone(), place.clone());
        menu.add("favorite", label, move || {
            let toggled = favorites::toggle(file.clone());
            change(&place, async move { toggled.await.map(drop) });
        });
    }
    let (drawing, parent) = (saving::Drawing::of_sticker(sticker), widget.downgrade());
    let on_pick = place.on_pick.clone();
    let notify: saving::Notify = Rc::new(move |text| on_pick(Pick::Toast(text)));
    menu.add("save", gettext("Save As…"), move || {
        if let Some(parent) = parent.upgrade() {
            saving::show(&parent, &drawing, &notify);
        }
    });
    if is_recent {
        let (file, place) = (sticker.sticker.clone(), place.clone());
        menu.add("forget", gettext("Remove From Recent"), move || {
            let request = functions::remove_recent_sticker(false, input(&file), client_id());
            change(&place, request);
        });
    }
    menu.open(widget);
}

fn show_gif(gif: &Rc<Animation>, widget: &gtk::Widget, place: &Place) {
    let menu = Menu::new();
    if let Some(content) = content_of(&Item::Gif(gif.clone())) {
        add_sending(&menu, &content, place);
    }
    if place.ways.is_some() {
        let (gif, place) = (gif.clone(), place.clone());
        menu.add("caption", gettext("Add Caption"), move || {
            (place.on_leave)();
            (place.on_pick)(Pick::Caption(Box::new((*gif).clone())));
        });
    }
    let (saved, parent, on_pick) = (gif.clone(), widget.downgrade(), place.on_pick.clone());
    menu.add("save", gettext("Save As…"), move || {
        if let Some(parent) = parent.upgrade() {
            let on_pick = on_pick.clone();
            let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
            let media = media::animation_media(&saved);
            save::save_as(&parent, &media, now as i32, move |text| {
                on_pick(Pick::Toast(text));
            });
        }
    });
    let (file, place) = (gif.animation.clone(), place.clone());
    menu.add("delete", gettext("Delete"), move || {
        let request = functions::remove_saved_animation(input(&file), client_id());
        change(&place, request);
    });
    menu.open(widget);
}

/// Every way that the open chat takes `content`.
fn add_sending(menu: &Menu, content: &InputMessageContent, place: &Place) {
    let Some(ways) = &place.ways else {
        return;
    };
    let ways = ways.get();
    let add = |name, label, pick: fn(Box<InputMessageContent>) -> Pick| {
        let (content, place) = (content.clone(), place.clone());
        menu.add(name, label, move || {
            (place.on_leave)();
            (place.on_pick)(pick(Box::new(content.clone())));
        });
    };
    add("send", gettext("Send"), Pick::Message);
    let Some(ways) = ways else {
        return;
    };
    if ways.is_silent {
        add("silent", gettext("Send Without Sound"), Pick::Silent);
    }
    if ways.is_later {
        let label = if ways.is_reminder {
            gettext("Set a Reminder")
        } else {
            gettext("Schedule Message")
        };
        add("later", label, Pick::Later);
    }
}

/// Shows what is left once Telegram has done it, or why it has not.
fn change(place: &Place, request: impl Future<Output = Result<(), Error>> + 'static) {
    let place = place.clone();
    glib::spawn_future_local(async move {
        match request.await {
            Ok(()) => (place.on_change)(),
            Err(error) => (place.on_pick)(Pick::Toast(error.message)),
        }
    });
}
