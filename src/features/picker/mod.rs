//! The panel behind the composer's smiley: emoji, stickers and saved GIFs.

mod board;
pub mod dock;
pub mod effect_chooser;
pub mod favorites;
mod load;
mod menu;
pub mod reaction_chooser;
mod recent;
pub mod saving;
pub mod set_dialog;
pub mod status_chooser;
mod strip;

pub use menu::SharedWays;
pub use strip::scroll_by_wheel;

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{InputFile, InputMessageContent};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Animation, File, FormattedText, InputAnimation, InputFileId, InputMessageAnimation,
    InputMessageSticker, InputSticker, Sticker,
};

use crate::components::custom_emoji;
use crate::components::widgets::{icon_button, leave_search};
use crate::libs::emoji::{self, SKIN_TONES};
use crate::libs::tdlib::{TdError, client_id, fire};
use board::{Board, Icon, Item, Section, Shape};

/// A window that has drawn fewer frames is still coming up.
const START_FRAMES: i64 = 20;
const START_LASTS: Duration = Duration::from_millis(500);
const HEIGHT: i32 = 400;
const WIDTH: i32 = EMOJI.cell * EMOJI.columns as i32;
const EMOJI: Shape = Shape {
    columns: 9,
    cell: 40,
    picture: 28,
    grows: false,
};
const STICKERS: Shape = Shape {
    columns: 5,
    cell: 72,
    picture: 64,
    grows: true,
};
const GIFS: Shape = Shape {
    columns: 3,
    cell: 120,
    picture: 112,
    grows: true,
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
    Silent(Box<InputMessageContent>),
    /// At a time that is asked for.
    Later(Box<InputMessageContent>),
    /// A GIF that gets a caption first.
    Caption(Box<Animation>),
    /// Nothing to send, but something to tell the user.
    Toast(String),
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
    /// The tabs and the button for the settings.
    bottom: gtk::Box,
    settings: gtk::Button,
    tab: Cell<Tab>,
    emoji: Rc<Board>,
    stickers: Rc<Board>,
    gifs: Rc<Board>,
    chat_id: Rc<Cell<i64>>,
    /// Whether the chat takes custom emoji, as last known.
    allows_custom: Cell<bool>,
    /// Something was picked since the recent ones were shown.
    is_stale: Cell<bool>,
    /// Until the window is up.
    is_waiting: Cell<bool>,
    /// Counts the loads; answers to older ones are dropped.
    turn: Cell<u32>,
}

/// `chat_id` is the chat the picks go to; without `ways` stickers and GIFs aren't sent there.
pub fn popover(
    chat_id: Rc<Cell<i64>>,
    ways: Option<SharedWays>,
    on_pick: impl Fn(Pick) + 'static,
) -> gtk::Popover {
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
    let on_pick: Rc<dyn Fn(Pick)> = Rc::new(on_pick);
    let picker = create(
        chat_id,
        ways,
        on_pick.clone(),
        send_with(on_pick),
        on_sent,
        false,
    );
    fill_popover(&popover, &picker);
    popover
}

/// A sticker or an emoji to put on a picture.
pub enum Decoration {
    Emoji(String),
    Sticker(Rc<Sticker>),
}

/// Stickers first, and no GIFs.
pub fn decoration_popover(on_pick: impl Fn(Decoration) + 'static) -> gtk::Popover {
    let popover = gtk::Popover::builder()
        .css_classes(["picker"])
        .position(gtk::PositionType::Top)
        .build();
    let weak = popover.downgrade();
    let on_pick = Rc::new(move |picked| {
        if let Some(popover) = weak.upgrade() {
            popover.popdown();
        }
        on_pick(picked);
    });
    let picked = on_pick.clone();
    let on_emoji: Rc<dyn Fn(Pick)> = Rc::new(move |pick| match pick {
        Pick::Emoji(text) => picked(Decoration::Emoji(text)),
        Pick::CustomEmoji(_, id) => {
            let picked = picked.clone();
            custom_emoji::find(id, move |sticker| {
                picked(Decoration::Sticker(Rc::new(sticker.clone())));
            });
        }
        _ => {}
    });
    let on_item = move |item: &Item| {
        if let Item::Sticker(sticker) = item {
            on_pick(Decoration::Sticker(sticker.clone()));
        }
    };
    let picker = create(Rc::default(), None, on_emoji, on_item, || {}, false);
    fill_popover(&popover, &picker);
    picker.tabs.set_active(1);
    if let Some(gifs) = picker.tabs.toggle(2) {
        picker.tabs.remove(&gifs);
    }
    popover
}

fn fill_popover(popover: &gtk::Popover, picker: &Picker) {
    picker.content.append(&picker.stack);
    picker.content.prepend(&picker.search);
    picker.content.append(&picker.bottom);
    picker.content.set_height_request(HEIGHT);
    popover.set_child(Some(&picker.content));
    let popover = popover.downgrade();
    picker.settings.connect_clicked(move |_| {
        if let Some(popover) = popover.upgrade() {
            popover.popdown();
        }
    });
}

/// Stickers and GIFs go to the chat at once.
fn send_with(on_pick: Rc<dyn Fn(Pick)>) -> impl Fn(&Item) + 'static {
    move |item| {
        if let Some(content) = content_of(item) {
            on_pick(Pick::Message(Box::new(content)));
        }
    }
}

fn create(
    chat_id: Rc<Cell<i64>>,
    ways: Option<SharedWays>,
    on_pick: Rc<dyn Fn(Pick)>,
    on_item: impl Fn(&Item) + 'static,
    on_sent: impl Fn() + Clone + 'static,
    is_docked: bool,
) -> Rc<Picker> {
    let on_item = Rc::new(on_item);
    let sends = ways.is_some();
    let this = Rc::new_cyclic(|this: &std::rc::Weak<Picker>| {
        let (weak, picked) = (this.clone(), on_pick.clone());
        let pick: Rc<dyn Fn(&Item)> = Rc::new(move |item| {
            pick_emoji(item, &picked);
            if let Some(this) = weak.upgrade() {
                this.show_picked();
            }
        });
        let toned = pick.clone();
        let (leaving, left) = (this.clone(), on_sent.clone());
        let changed = this.clone();
        let place = menu::Place {
            on_pick: on_pick.clone(),
            ways,
            on_leave: Rc::new(move || {
                if let Some(this) = leaving.upgrade() {
                    this.is_stale.set(true);
                }
                left();
            }),
            on_change: Rc::new(move || {
                if let Some(this) = changed.upgrade() {
                    this.refresh();
                }
            }),
            is_set: false,
        };
        let (for_emoji, for_sticker, for_gif) = (place.clone(), place.clone(), place);
        let emoji = Board::new(
            EMOJI,
            &gettext("No Emoji Found"),
            move |item, _| pick(item),
            move |item, is_recent, button| match item {
                Item::Emoji(..) => show_tones(item, button, &toned),
                _ => menu::show(item, is_recent, button, &for_emoji),
            },
        );
        let weak = this.clone();
        let send = move |item: &Item, _: &gtk::Widget| {
            on_item(item);
            if let Some(this) = weak.upgrade() {
                this.is_stale.set(true);
            }
            on_sent();
        };
        let stickers = Board::new(
            STICKERS,
            &gettext("No Stickers\nClick a sticker in a chat to add its set."),
            send.clone(),
            move |item, is_recent, button| menu::show(item, is_recent, button, &for_sticker),
        );
        let gifs = Board::new(
            GIFS,
            &gettext("No Saved GIFs\nRight-click a GIF in a chat to save it."),
            send,
            move |item, is_recent, button| menu::show(item, is_recent, button, &for_gif),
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
                .hexpand(true)
                .css_classes(["round"])
                .build(),
            bottom: gtk::Box::builder().spacing(6).build(),
            settings: icon_button("ggram-gear-symbolic", &gettext("Stickers and Emoji")),
            tab: Cell::new(Tab::Emoji),
            emoji,
            stickers,
            gifs,
            chat_id,
            allows_custom: Cell::default(),
            is_stale: Cell::default(),
            is_waiting: Cell::default(),
            turn: Cell::default(),
        }
    });
    this.settings.set_visible(sends);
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
        self.settings.add_css_class("circular");
        self.settings.set_valign(gtk::Align::Center);
        self.settings.set_action_name(Some("win.sticker-settings"));
        self.bottom.append(&self.tabs);
        self.bottom.append(&self.settings);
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
        self.search.connect_stop_search(leave_search);
        self.search.connect_search_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.refresh();
            }
        });
        let this = self.clone();
        self.content.connect_map(move |content| {
            this.search.set_text("");
            // Beside the chat the keyboard stays with the message.
            if !this.is_docked {
                this.search.grab_focus();
            }
            // The labels of the tabs make a popover wider in some languages.
            if !this.is_docked {
                let (_, width, ..) = content.measure(gtk::Orientation::Horizontal, -1);
                for board in [&this.emoji, &this.stickers, &this.gifs] {
                    board.fit(width);
                }
            }
            let is_up = |clock: gdk::FrameClock| clock.frame_counter() >= START_FRAMES;
            if !this.is_docked || content.frame_clock().is_some_and(is_up) {
                this.is_waiting.set(false);
                this.refresh();
                return;
            }
            // The window and the chats go first.
            this.is_waiting.set(true);
            let this = this.clone();
            let content = content.clone();
            glib::timeout_add_local_once(START_LASTS, move || {
                if this.is_waiting.replace(false) && content.is_mapped() {
                    this.refresh();
                }
            });
        });
    }

    fn board(&self, tab: Tab) -> &Rc<Board> {
        match tab {
            Tab::Emoji => &self.emoji,
            Tab::Stickers => &self.stickers,
            Tab::Gifs => &self.gifs,
        }
    }

    fn set_width(self: &Rc<Self>, width: i32) {
        for board in [&self.emoji, &self.stickers, &self.gifs] {
            board.set_width(width);
        }
    }

    /// Emoji don't move under the pointer that is picking from the recent ones.
    fn show_picked(self: &Rc<Self>) {
        self.is_stale.set(true);
        if self.emoji.active() != Some(0) {
            self.refresh_stale();
        }
    }

    fn refresh_stale(self: &Rc<Self>) {
        if self.is_stale.get() {
            self.refresh();
        }
    }

    fn refresh(self: &Rc<Self>) {
        self.is_stale.set(false);
        let query = self.search.text().trim().to_lowercase();
        match self.tab.get() {
            Tab::Emoji if query.is_empty() => {
                // The sets follow; those that are there stay meanwhile.
                if !self.emoji.has_sections() {
                    self.emoji.set(emoji_sections(self.allows_custom.get()));
                }
                let this = self.clone();
                self.load(Tab::Emoji, async move {
                    let allows_custom = load::allows_custom(this.chat_id.get()).await;
                    this.allows_custom.set(allows_custom);
                    let sets = if allows_custom {
                        load::installed_emoji().await
                    } else {
                        Vec::new()
                    };
                    Ok(emoji_sections(allows_custom)
                        .into_iter()
                        .chain(sets)
                        .collect())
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

fn emoji_sections(allows_custom: bool) -> Vec<Section> {
    let all = emoji::all();
    let recent = recent::items(allows_custom);
    let mut sections = vec![Section {
        id: 0,
        title: gettext("Recent"),
        icon: Icon::Recent,
        count: recent.len(),
        items: recent,
    }];
    for (group, icon) in GROUPS {
        let items = all.iter().enumerate();
        let items: Vec<Item> = items
            .filter(|(_, emoji)| emoji.group == group)
            .map(|(index, emoji)| Item::emoji(index, emoji))
            .collect();
        sections.push(Section {
            id: 0,
            title: group_title(group),
            icon: Icon::Category(icon),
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

fn pick_emoji(item: &Item, on_pick: &Rc<dyn Fn(Pick)>) {
    match item {
        Item::Emoji(text, _) => {
            recent::add(item);
            on_pick(Pick::Emoji(text.clone()));
        }
        Item::Sticker(sticker) => {
            if let Some(id) = custom_emoji::id_of(sticker) {
                recent::add(&Item::Custom(id));
                on_pick(Pick::CustomEmoji(sticker.emoji.clone(), id));
            }
        }
        Item::Custom(id) => {
            recent::add(item);
            let (on_pick, id) = (on_pick.clone(), *id);
            custom_emoji::find(id, move |sticker| {
                on_pick(Pick::CustomEmoji(sticker.emoji.clone(), id));
            });
        }
        Item::Gif(_) => {}
    }
}

/// The skin tones of an emoji that has them, in a row above it.
fn show_tones(item: &Item, button: &gtk::Widget, on_pick: &Rc<dyn Fn(&Item)>) {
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
            on_pick(&Item::Emoji(text.clone(), None));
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
        Item::Gif(gif) => Some(gif_content(gif, None)),
    }
}

fn sticker_content(sticker: &Sticker) -> InputMessageContent {
    InputMessageContent::InputMessageSticker(InputMessageSticker {
        sticker: InputSticker {
            sticker: input(&sticker.sticker),
            thumbnail: None,
            width: sticker.width,
            height: sticker.height,
        },
        emoji: sticker.emoji.clone(),
    })
}

pub fn gif_content(gif: &Animation, caption: Option<FormattedText>) -> InputMessageContent {
    InputMessageContent::InputMessageAnimation(InputMessageAnimation {
        animation: InputAnimation {
            animation: input(&gif.animation),
            thumbnail: None,
            added_sticker_file_ids: Vec::new(),
            duration: gif.duration,
            width: gif.width,
            height: gif.height,
        },
        caption,
        show_caption_above_media: false,
        has_spoiler: false,
    })
}
