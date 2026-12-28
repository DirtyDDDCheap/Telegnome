//! A set of stickers or custom emoji, opened from one of them in a chat or a profile: look
//! through it, add it, remove it, or use one of it.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::StickerType;
use tdlib_rs::functions;

use super::board::{Board, Icon, Item, Section, Shape};
use super::{EMOJI, Pick, content_of, load, menu, saving};
use crate::components::custom_emoji::{self, CustomEmoji};
use crate::libs::tdlib::{client_id, option_bool};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 480;
const SHAPE: Shape = Shape {
    columns: 4,
    cell: 92,
    picture: 80,
    grows: false,
};

const ROW_EMOJI: i32 = 32;

pub type OnPick = Rc<dyn Fn(Pick)>;
pub type OnError = Rc<dyn Fn(String)>;

/// Without `on_pick` the set can only be looked at and added.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    set_id: i64,
    on_pick: Option<OnPick>,
    on_error: OnError,
) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        let is_premium = option_bool("is_premium").await == Some(true);
        match load::set(set_id).await {
            Ok(set) => show(&parent, set, is_premium, on_pick, on_error),
            Err(error) => on_error(error.to_string()),
        }
    });
}

/// Lists the sets, each of which opens on its own; a single one opens at once.
pub fn present_all(
    parent: &impl IsA<gtk::Widget>,
    set_ids: Vec<i64>,
    on_pick: OnPick,
    on_error: OnError,
) {
    if let [set_id] = set_ids[..] {
        present(parent, set_id, Some(on_pick), on_error);
        return;
    }
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        let mut sets = Vec::new();
        for set_id in set_ids {
            match load::set(set_id).await {
                Ok(set) => sets.push(set),
                Err(error) => on_error(error.to_string()),
            }
        }
        if !sets.is_empty() {
            show_list(&parent, &sets, &on_pick, &on_error);
        }
    });
}

fn show_list(
    parent: &gtk::Widget,
    sets: &[tdlib_rs::types::StickerSet],
    on_pick: &OnPick,
    on_error: &OnError,
) {
    let group = adw::PreferencesGroup::new();
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(gettext("Emoji Sets"))
        .content_width(WIDTH)
        .child(&view)
        .build();

    for set in sets {
        let row = adw::ActionRow::builder()
            .title(&set.title)
            .use_markup(false)
            .subtitle(count_of(set))
            .activatable(true)
            .build();
        if let Some(id) = set.stickers.first().and_then(custom_emoji::id_of) {
            let picture = CustomEmoji::new(ROW_EMOJI);
            picture.show(id);
            row.add_prefix(picture.root());
            // The picture's downloads go with the row.
            row.connect_destroy(move |_| picture.clear());
        }
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));

        let list = dialog.downgrade();
        let on_pick = on_pick.clone();
        let picked: OnPick = Rc::new(move |pick| {
            on_pick(pick);
            if let Some(list) = list.upgrade() {
                list.close();
            }
        });
        let (set_id, on_error) = (set.id, on_error.clone());
        row.connect_activated(move |row| {
            present(row, set_id, Some(picked.clone()), on_error.clone());
        });
        group.add(&row);
    }
    dialog.present(Some(parent));
}

fn count_of(set: &tdlib_rs::types::StickerSet) -> String {
    let count = set.stickers.len();
    let text = if is_emoji(set) {
        ngettext("{count} emoji", "{count} emoji", count as u32)
    } else {
        ngettext("{count} sticker", "{count} stickers", count as u32)
    };
    text.replace("{count}", &count.to_string())
}

fn is_emoji(set: &tdlib_rs::types::StickerSet) -> bool {
    set.sticker_type == StickerType::CustomEmoji
}

/// Without Premium a custom emoji can only be sent as the plain one.
fn pick_of(item: &Item, is_premium: bool) -> Option<Pick> {
    if let Item::Sticker(sticker) = item
        && let Some(id) = custom_emoji::id_of(sticker)
    {
        let emoji = sticker.emoji.clone();
        return Some(if is_premium {
            Pick::CustomEmoji(emoji, id)
        } else {
            Pick::Emoji(emoji)
        });
    }
    Some(Pick::Message(Box::new(content_of(item)?)))
}

fn show(
    parent: &gtk::Widget,
    set: tdlib_rs::types::StickerSet,
    is_premium: bool,
    on_pick: Option<OnPick>,
    on_error: OnError,
) {
    let count = set.stickers.len();
    let subtitle = count_of(&set);
    let is_emoji = is_emoji(&set);
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&set.title, &subtitle))
        .build();
    let button = gtk::Button::builder().css_classes(["pill"]).build();
    let buttons = gtk::Box::builder()
        .css_classes(["set-buttons"])
        .spacing(8)
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_bottom_bar(&buttons);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&view));
    let dialog = adw::Dialog::builder()
        .title(&set.title)
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&toasts)
        .build();

    let leaving = dialog.downgrade();
    // The window hides what the chat behind it says.
    let toasts = toasts.downgrade();
    let notify: OnError = Rc::new(move |text| match toasts.upgrade() {
        Some(toasts) if toasts.is_mapped() => {
            let toast = adw::Toast::builder().title(&text).use_markup(false).build();
            toasts.add_toast(toast);
        }
        _ => on_error(text),
    });
    buttons.append(&button);
    buttons.append(&saving::set_button(&set, notify.clone()));
    let failed = notify.clone();
    let sends = on_pick.is_some();
    let picked = on_pick.clone();
    let place = menu::Place {
        on_pick: Rc::new(move |pick| match (pick, &picked) {
            (Pick::Toast(text), _) => failed(text),
            (pick, Some(on_pick)) => on_pick(pick),
            _ => {}
        }),
        // The chat itself asks for the time where a message needs one.
        ways: sends.then(Rc::default),
        on_leave: Rc::new(move || {
            if let Some(dialog) = leaving.upgrade() {
                dialog.close();
            }
        }),
        on_change: Rc::new(|| {}),
        is_set: true,
    };
    let weak = dialog.downgrade();
    let board = Board::new(
        if is_emoji { EMOJI } else { SHAPE },
        "",
        move |item, _| {
            let (Some(on_pick), Some(pick)) = (&on_pick, pick_of(item, is_premium)) else {
                return;
            };
            on_pick(pick);
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
        },
        move |item, _, widget| menu::show(item, false, widget, &place),
    );
    board.set(vec![Section {
        id: 0,
        title: String::new(),
        icon: Icon::Named("ggram-emoji-symbolic"),
        count,
        items: set.stickers.into_iter().map(Item::sticker).collect(),
    }]);
    view.set_content(Some(&board.root));

    let is_installed = Rc::new(Cell::new(set.is_installed && !set.is_archived));
    show_state(&button, is_emoji, is_installed.get());
    button.connect_clicked(move |button| {
        let (button, is_installed) = (button.clone(), is_installed.clone());
        let notify = notify.clone();
        button.set_sensitive(false);
        glib::spawn_future_local(async move {
            let install = !is_installed.get();
            match functions::change_sticker_set(set.id, install, false, client_id()).await {
                Ok(()) => is_installed.set(install),
                Err(error) => notify(error.message),
            }
            show_state(&button, is_emoji, is_installed.get());
            button.set_sensitive(true);
        });
    });
    dialog.present(Some(parent));
}

fn show_state(button: &gtk::Button, is_emoji: bool, is_installed: bool) {
    button.set_label(&match (is_emoji, is_installed) {
        (true, true) => gettext("Remove Emoji"),
        (true, false) => gettext("Add Emoji"),
        (false, true) => gettext("Remove Stickers"),
        (false, false) => gettext("Add Stickers"),
    });
    if is_installed {
        button.remove_css_class("suggested-action");
    } else {
        button.add_css_class("suggested-action");
    }
}
