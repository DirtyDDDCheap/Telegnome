//! The panel behind the composer's smiley: emoji, stickers and saved GIFs.

mod board;
pub mod dock;
mod load;
pub mod reaction_chooser;
mod recent;
pub mod set_dialog;

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{InputFile, InputMessageContent};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Animation, File, InputFileId, InputMessageAnimation, InputMessageSticker, Sticker,
};

use crate::components::custom_emoji;
use crate::components::widgets::popup_menu;
use crate::libs::emoji::{self, SKIN_TONES};
use crate::libs::tdlib::{TdError, client_id, fire};
use board::{Board, Icon, Item, Section, Shape};

const HEIGHT: i32 = 400;
/// The emoji and the scrollbar.
const WIDTH: i32 = EMOJI.cell * EMOJI.columns as i32 + 12;
const EMOJI: Shape = Shape {
    columns: 9,
    cell: 40,
    picture: 28,
};
const STICKERS: Shape = Shape {
    columns: 5,
    cell: 72,
    picture: 64,
};
const GIFS: Shape = Shape {
    columns: 3,
    cell: 120,
    picture: 112,
};

/// GTK's emoji groups; the missing number is the skin tone samples.
const GROUPS: [(u32, &str); 9] = [
    (0, "😀"),
    (1, "👋"),
    (3, "🐻"),
    (4, "🍔"),
    (5, "✈️"),
    (6, "⚽"),
    (7, "💡"),
    (8, "❤️"),
    (9, "🏁"),
];

#[derive(Debug)]
pub enum Pick {
    Emoji(String),
    /// A custom emoji and the plain one that it stands for.
    CustomEmoji(String, i64),
    /// A sticker or a GIF, sent at once.
    Message(Box<InputMessageContent>),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Emoji,
    Stickers,
    Gifs,
}

const TABS: [Tab; 3] = [Tab::Emoji, Tab::Stickers, Tab::Gifs];

impl Tab {
    fn label(self) -> String {
        match self {
            Self::Emoji => gettext("Emoji"),
            Self::Stickers => gettext("Stickers"),
            Self::Gifs => gettext("GIFs"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Emoji => "emoji",
            Self::Stickers => "stickers",
            Self::Gifs => "gifs",
        }
    }
}

struct Picker {
    content: gtk::Box,
    /// In the side panel, not in a popover.
    is_docked: bool,
    search: gtk::SearchEntry,
    stack: gtk::Stack,
    tabs: adw::ToggleGroup,
    tab: Cell<Tab>,
    emoji: Rc<Board>,
    stickers: Rc<Board>,
    gifs: Rc<Board>,
    chat_id: Rc<Cell<i64>>,
    /// Counts the loads; answers to older ones are dropped.
    turn: Cell<u32>,
}

/// `chat_id` is the chat the picks go to.
pub fn popover(chat_id: Rc<Cell<i64>>, on_pick: impl Fn(Pick) + 'static) -> gtk::Popover {
    let popover = gtk::Popover::builder()
        .css_classes(["picker"])
        .position(gtk::PositionType::Top)
        .build();
    let weak = popover.downgrade();
    let on_sent = move || {
        if let Some(popover) = weak.upgrade() {
            popover.popdown();
        }
    };
    let picker = create(chat_id, on_pick, on_sent, false);
    picker.content.append(&picker.stack);
    picker.content.prepend(&picker.search);
    picker.content.append(&picker.tabs);
    picker.content.set_height_request(HEIGHT);
    popover.set_child(Some(&picker.content));
    popover
}

fn create(
    chat_id: Rc<Cell<i64>>,
    on_pick: impl Fn(Pick) + 'static,
    on_sent: impl Fn() + Clone + 'static,
    is_docked: bool,
) -> Rc<Picker> {
    let on_pick: Rc<dyn Fn(Pick)> = Rc::new(on_pick);

    let picked = on_pick.clone();
    let toned = on_pick.clone();
    let emoji = Board::new(
        EMOJI,
        &gettext("No Emoji Found"),
        move |item, _| pick_emoji(item, &*picked),
        move |item, button| show_tones(item, button, &toned),
    );
    let send = {
        move |item: &Item, _: &gtk::Widget| {
            if let Some(content) = content_of(item) {
                on_pick(Pick::Message(Box::new(content)));
            }
            on_sent();
        }
    };
    let this = Rc::new_cyclic(|this: &std::rc::Weak<Picker>| {
        let (for_sticker, for_gif) = (this.clone(), this.clone());
        let stickers = Board::new(
            STICKERS,
            &gettext("No Stickers\nClick a sticker in a chat to add its set."),
            send.clone(),
            move |item, button| show_sticker_menu(item, button, &for_sticker),
        );
        let gifs = Board::new(
            GIFS,
            &gettext("No Saved GIFs\nRight-click a GIF in a chat to save it."),
            send,
            move |item, button| show_gif_menu(item, button, &for_gif),
        );
        Picker {
            content: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .width_request(WIDTH)
                .build(),
            is_docked,
            search: gtk::SearchEntry::new(),
            stack: gtk::Stack::builder().vexpand(true).build(),
            tabs: adw::ToggleGroup::builder()
                .homogeneous(true)
                .css_classes(["round"])
                .build(),
            tab: Cell::new(Tab::Emoji),
            emoji,
            stickers,
            gifs,
            chat_id,
            turn: Cell::default(),
        }
    });
    this.build();
    this
}

impl Picker {
    fn build(self: &Rc<Self>) {
        for tab in TABS {
            self.tabs
                .add(adw::Toggle::builder().label(tab.label()).build());
            self.stack
                .add_named(&self.board(tab).root, Some(tab.name()));
        }
        // The handlers own the picker, its content owns the handlers.
        let this = Rc::downgrade(self);
        self.tabs.connect_active_notify(move |tabs| {
            let tab = usize::try_from(tabs.active())
                .ok()
                .and_then(|index| TABS.get(index));
            if let (Some(this), Some(&tab)) = (this.upgrade(), tab) {
                this.tab.set(tab);
                this.stack.set_visible_child_name(tab.name());
                this.search.set_visible(tab != Tab::Gifs);
                this.refresh();
            }
        });
        let this = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.refresh();
            }
        });
        let this = self.clone();
        self.content.connect_map(move |_| {
            this.search.set_text("");
            this.refresh();
            // Beside the chat the keyboard stays with the message.
            if !this.is_docked {
                this.search.grab_focus();
            }
        });
    }

    fn board(&self, tab: Tab) -> &Rc<Board> {
        match tab {
            Tab::Emoji => &self.emoji,
            Tab::Stickers => &self.stickers,
            Tab::Gifs => &self.gifs,
        }
    }

    fn refresh(self: &Rc<Self>) {
        let query = self.search.text().trim().to_lowercase();
        match self.tab.get() {
            Tab::Emoji if query.is_empty() => {
                self.emoji.set(emoji_sections());
                let chat_id = self.chat_id.get();
                self.load(Tab::Emoji, async move {
                    let sets = load::emoji_sets(chat_id).await;
                    Ok(emoji_sections().into_iter().chain(sets).collect())
                });
            }
            Tab::Emoji => {
                // Drops an answer that is still on its way.
                self.turn.set(self.turn.get().wrapping_add(1));
                self.emoji.set(found_emoji(&query));
            }
            Tab::Stickers if query.is_empty() => self.load(Tab::Stickers, load::stickers()),
            Tab::Stickers => {
                self.load(
                    Tab::Stickers,
                    load::found_stickers(query, self.chat_id.get()),
                );
            }
            Tab::Gifs => self.load(Tab::Gifs, load::gifs()),
        }
    }

    fn load(
        self: &Rc<Self>,
        tab: Tab,
        sections: impl Future<Output = Result<Vec<Section>, TdError>> + 'static,
    ) {
        let turn = self.turn.get().wrapping_add(1);
        self.turn.set(turn);
        let this = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(sections) = sections.await
                && this.turn.get() == turn
            {
                this.board(tab).set(sections);
            }
        });
    }
}

fn emoji_sections() -> Vec<Section> {
    let all = emoji::all();
    let recent = recent::load()
        .into_iter()
        .map(|text| Item::Emoji(text, None));
    let recent: Vec<Item> = recent.collect();
    let mut sections = Vec::new();
    if !recent.is_empty() {
        sections.push(Section {
            id: 0,
            title: gettext("Recent"),
            icon: Icon::Named("ggram-clock-symbolic"),
            count: recent.len(),
            items: recent,
        });
    }
    for (group, icon) in GROUPS {
        let items = all.iter().enumerate();
        let items: Vec<Item> = items
            .filter(|(_, emoji)| emoji.group == group)
            .map(|(index, emoji)| Item::emoji(index, emoji))
            .collect();
        sections.push(Section {
            id: 0,
            title: group_title(group),
            icon: Icon::Text(icon),
            count: items.len(),
            items,
        });
    }
    sections
}

fn group_title(group: u32) -> String {
    match group {
        0 => gettext("Smileys & Emotions"),
        1 => gettext("People"),
        3 => gettext("Animals & Nature"),
        4 => gettext("Food & Drink"),
        5 => gettext("Travel & Places"),
        6 => gettext("Activities"),
        7 => gettext("Objects"),
        8 => gettext("Symbols"),
        _ => gettext("Flags"),
    }
}

fn found_emoji(query: &str) -> Vec<Section> {
    let all = emoji::all();
    let found = all.iter().enumerate();
    let items: Vec<Item> = found
        .filter(|(_, emoji)| emoji.matches(query))
        .map(|(index, emoji)| Item::emoji(index, emoji))
        .collect();
    vec![Section {
        id: 0,
        title: String::new(),
        icon: Icon::Named("ggram-search-symbolic"),
        count: items.len(),
        items,
    }]
}

fn pick_emoji(item: &Item, on_pick: &dyn Fn(Pick)) {
    match item {
        Item::Emoji(text, _) => {
            recent::add(text);
            on_pick(Pick::Emoji(text.clone()));
        }
        Item::Sticker(sticker) => {
            if let Some(id) = custom_emoji::id_of(sticker) {
                on_pick(Pick::CustomEmoji(sticker.emoji.clone(), id));
            }
        }
        _ => {}
    }
}

/// The skin tones of an emoji that has them, in a row above it.
fn show_tones(item: &Item, button: &gtk::Widget, on_pick: &Rc<dyn Fn(Pick)>) {
    let Item::Emoji(_, Some(index)) = item else {
        return;
    };
    let all = emoji::all();
    let Some(emoji) = all.get(*index).filter(|emoji| emoji.has_tones()) else {
        return;
    };

    let row = gtk::Box::default();
    let popover = gtk::Popover::builder().child(&row).build();
    let tones = [None].into_iter().chain(SKIN_TONES.map(Some));
    for text in tones.map(|tone| emoji.with_tone(tone)) {
        let button = gtk::Button::builder()
            .label(&text)
            .css_classes(["flat", "picker-item"])
            .width_request(EMOJI.cell)
            .height_request(EMOJI.cell)
            .build();
        let (on_pick, popover) = (on_pick.clone(), popover.downgrade());
        button.connect_clicked(move |_| {
            pick_emoji(&Item::Emoji(text.clone(), None), &*on_pick);
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        row.append(&button);
    }
    popover.set_parent(button);
    popover.connect_closed(|popover| {
        // A button that leaves the board meanwhile has to outlive its popover.
        let (popover, button) = (popover.clone(), popover.parent());
        glib::idle_add_local_once(move || {
            popover.unparent();
            drop(button);
        });
    });
    popover.popup();
}

fn show_sticker_menu(item: &Item, button: &gtk::Widget, picker: &std::rc::Weak<Picker>) {
    let Item::Sticker(sticker) = item else {
        return;
    };
    let (sticker, button, picker) = (sticker.clone(), button.clone(), picker.clone());
    glib::spawn_future_local(async move {
        let file = &sticker.sticker;
        let favorites = load::favorites().await;
        let is_favorite = favorites.iter().any(|other| other.sticker.id == file.id);
        if is_favorite {
            let request = functions::remove_favorite_sticker(input(file), client_id());
            show_menu(&button, gettext("Remove from Favorites"), &picker, request);
        } else {
            let request = functions::add_favorite_sticker(input(file), client_id());
            show_menu(&button, gettext("Add to Favorites"), &picker, request);
        }
    });
}

fn show_gif_menu(item: &Item, button: &gtk::Widget, picker: &std::rc::Weak<Picker>) {
    if let Item::Gif(gif) = item {
        let request = functions::remove_saved_animation(input(&gif.animation), client_id());
        show_menu(button, gettext("Delete"), picker, request);
    }
}

/// A menu of one item, which sends `request` and shows what changed.
fn show_menu(
    button: &gtk::Widget,
    label: String,
    picker: &std::rc::Weak<Picker>,
    request: impl Future<Output = Result<(), tdlib_rs::types::Error>> + 'static,
) {
    let action = gio::SimpleAction::new("run", None);
    let (request, picker) = (Cell::new(Some(request)), picker.clone());
    action.connect_activate(move |_, _| {
        let (Some(request), picker) = (request.take(), picker.clone()) else {
            return;
        };
        glib::spawn_future_local(async move {
            let _ = request.await;
            if let Some(picker) = picker.upgrade() {
                picker.refresh();
            }
        });
    });
    let group = gio::SimpleActionGroup::new();
    group.add_action(&action);
    button.insert_action_group("picker", Some(&group));

    let menu = gio::Menu::new();
    menu.append(Some(&label), Some("picker.run"));
    let (x, y) = (button.width() / 2, button.height() / 2);
    popup_menu(Some(button), &menu, x.into(), y.into(), &|_, _| {});
}

/// Keeps the GIF of a message for the GIFs tab.
pub fn save_gif(file: &File) {
    fire(functions::add_saved_animation(input(file), client_id()));
}

fn input(file: &File) -> InputFile {
    InputFile::Id(InputFileId { id: file.id })
}

fn content_of(item: &Item) -> Option<InputMessageContent> {
    match item {
        Item::Emoji(..) | Item::Custom(_) => None,
        Item::Sticker(sticker) => Some(sticker_content(sticker)),
        Item::Gif(gif) => Some(gif_content(gif)),
    }
}

fn sticker_content(sticker: &Sticker) -> InputMessageContent {
    InputMessageContent::InputMessageSticker(InputMessageSticker {
        sticker: input(&sticker.sticker),
        thumbnail: None,
        width: sticker.width,
        height: sticker.height,
        emoji: sticker.emoji.clone(),
    })
}

fn gif_content(gif: &Animation) -> InputMessageContent {
    InputMessageContent::InputMessageAnimation(InputMessageAnimation {
        animation: input(&gif.animation),
        thumbnail: None,
        added_sticker_file_ids: Vec::new(),
        duration: gif.duration,
        width: gif.width,
        height: gif.height,
        caption: None,
        show_caption_above_media: false,
        has_spoiler: false,
    })
}
