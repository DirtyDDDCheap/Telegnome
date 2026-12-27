//! The reaction that a double click gives, if the user chose so.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::ReactionType;
use tdlib_rs::functions;
use tdlib_rs::types::{ReactionTypeCustomEmoji, ReactionTypeEmoji};

use super::super::{SettingsMsg, toast_error};
use crate::components::custom_emoji::CustomEmoji;
use crate::features::picker::reaction_chooser;
use crate::features::reactions::Symbol;
use crate::libs::emoji::as_picture;
use crate::libs::tdlib::{call, client_id, option_bool};
use crate::modules::store::SharedStore;

const SIDE: i32 = 24;
/// Telegram's own reactions that every chat may take.
const USUAL: &[&str] = &[
    "❤",
    "👍",
    "👎",
    "🔥",
    "🥰",
    "👏",
    "😁",
    "🤔",
    "🤯",
    "😱",
    "🤬",
    "😢",
    "🎉",
    "🤩",
    "🤮",
    "💩",
    "🙏",
    "👌",
    "🕊",
    "🤡",
    "🥱",
    "🥴",
    "😍",
    "🐳",
    "❤‍🔥",
    "🌚",
    "🌭",
    "💯",
    "🤣",
    "⚡",
    "🍌",
    "🏆",
    "💔",
    "🤨",
    "😐",
    "🍓",
    "🍾",
    "💋",
    "🖕",
    "😈",
    "😴",
    "😭",
    "🤓",
    "👻",
    "👨‍💻",
    "👀",
    "🎃",
    "🙈",
    "😇",
    "😨",
    "🤝",
    "✍",
    "🤗",
    "🫡",
    "🎅",
    "🎄",
    "☃",
    "💅",
    "🤪",
    "🗿",
    "🆒",
    "💘",
    "🙉",
    "🦄",
    "😘",
    "💊",
    "🙊",
    "😎",
    "👾",
    "🤷",
    "😡",
];

#[derive(Clone)]
pub struct QuickReaction {
    row: adw::ActionRow,
    label: gtk::Label,
    custom: CustomEmoji,
    store: SharedStore,
    toast: Sender<SettingsMsg>,
}

impl QuickReaction {
    pub fn new(store: &SharedStore, toast: &Sender<SettingsMsg>) -> Self {
        let this = Self {
            row: adw::ActionRow::builder()
                .title(gettext("Quick Reaction"))
                .subtitle(gettext(
                    "For a double click beside a message, if General is set to that",
                ))
                .build(),
            label: gtk::Label::builder().css_classes(["title-3"]).build(),
            custom: CustomEmoji::new(SIDE),
            store: store.clone(),
            toast: toast.clone(),
        };
        let shown = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        shown.append(&this.label);
        shown.append(this.custom.root());
        let button = gtk::MenuButton::builder()
            .child(&shown)
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .tooltip_text(gettext("Change"))
            .build();
        this.row.add_suffix(&button);
        this.row.set_activatable_widget(Some(&button));

        let picked = this.clone();
        let menu = button.downgrade();
        relm4::spawn_local(async move {
            let has_sets = option_bool("is_premium").await == Some(true);
            let Some(menu) = menu.upgrade() else { return };
            let usual = USUAL.iter().map(|&it| Symbol::Emoji(it.to_owned()));
            let chooser =
                reaction_chooser::popover(usual.collect(), has_sets, move |it, symbol| {
                    it.popdown();
                    picked.set(symbol);
                });
            menu.set_popover(Some(&chooser));
        });
        this
    }

    pub fn row(&self) -> &adw::ActionRow {
        &self.row
    }

    pub fn show(&self) {
        let quick = self.store.borrow().quick_reaction.clone();
        let symbol = quick.as_ref().and_then(Symbol::of);
        self.show_symbol(&symbol.unwrap_or_else(|| Symbol::Emoji("❤".to_owned())));
    }

    fn show_symbol(&self, symbol: &Symbol) {
        let emoji = match symbol {
            Symbol::Emoji(emoji) => as_picture(emoji),
            Symbol::Custom(_) => String::new(),
        };
        self.label.set_visible(!emoji.is_empty());
        self.label.set_label(&emoji);
        match symbol {
            Symbol::Emoji(_) => self.custom.clear(),
            Symbol::Custom(id) => self.custom.show(*id),
        }
        self.custom
            .root()
            .set_visible(matches!(symbol, Symbol::Custom(_)));
    }

    /// Telegram answers with an update.
    fn set(&self, symbol: Symbol) {
        self.show_symbol(&symbol);
        let this = self.clone();
        relm4::spawn_local(async move {
            let kind = match symbol {
                Symbol::Emoji(emoji) => ReactionType::Emoji(ReactionTypeEmoji { emoji }),
                Symbol::Custom(custom_emoji_id) => {
                    ReactionType::CustomEmoji(ReactionTypeCustomEmoji { custom_emoji_id })
                }
            };
            let request = functions::set_default_reaction_type(kind.clone(), client_id());
            match call(request).await {
                Ok(()) => this.store.borrow_mut().quick_reaction = Some(kind),
                Err(error) => {
                    toast_error(&this.toast, &error);
                    this.show();
                }
            }
        });
    }
}
