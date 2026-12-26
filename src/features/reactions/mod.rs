use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{AvailableReactions, ChatAvailableReactions, ReactionType};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, MessageInteractionInfo, ReactionTypeCustomEmoji, ReactionTypeEmoji};

use crate::components::custom_emoji::CustomEmoji;
use crate::components::widgets::MenuEntry;
use crate::features::picker::reaction_chooser;
use crate::libs::emoji::as_picture;
use crate::libs::tdlib;

const QUICK_COUNT: usize = 6;
const ROW_SIZE: i32 = 8;
const QUICK_ROW: &str = "reactions";
const TOGGLE_ACTION: &str = "reaction.toggle";
const PILL_EMOJI: i32 = 18;
const QUICK_EMOJI: i32 = 24;

/// What a reaction looks like.
#[derive(Clone, Debug, PartialEq)]
pub enum Symbol {
    Emoji(String),
    /// The id of a custom emoji.
    Custom(i64),
}

impl Symbol {
    /// Paid reactions have none.
    fn of(kind: &ReactionType) -> Option<Self> {
        match kind {
            ReactionType::Emoji(ReactionTypeEmoji { emoji }) => Some(Self::Emoji(emoji.clone())),
            ReactionType::CustomEmoji(custom) => Some(Self::Custom(custom.custom_emoji_id)),
            ReactionType::Paid => None,
        }
    }

    /// For the target of an action: no emoji is a number.
    fn key(&self) -> String {
        match self {
            Self::Emoji(emoji) => emoji.clone(),
            Self::Custom(id) => id.to_string(),
        }
    }

    fn from_key(key: String) -> Self {
        match key.parse() {
            Ok(id) => Self::Custom(id),
            Err(_) => Self::Emoji(key),
        }
    }

    fn into_type(self) -> ReactionType {
        match self {
            Self::Emoji(emoji) => ReactionType::Emoji(ReactionTypeEmoji { emoji }),
            Self::Custom(custom_emoji_id) => {
                ReactionType::CustomEmoji(ReactionTypeCustomEmoji { custom_emoji_id })
            }
        }
    }
}

/// One reaction of a message, as a pill shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub symbol: Symbol,
    pub count: i32,
    pub is_chosen: bool,
}

/// Paid reactions have no pill.
pub fn from_info(info: Option<&MessageInteractionInfo>) -> Vec<Reaction> {
    let Some(reactions) = info.and_then(|info| info.reactions.as_ref()) else {
        return Vec::new();
    };

    reactions
        .reactions
        .iter()
        .filter_map(|reaction| {
            Some(Reaction {
                symbol: Symbol::of(&reaction.r#type)?,
                count: reaction.total_count,
                is_chosen: reaction.is_chosen,
            })
        })
        .collect()
}

/// A chat whose reactions are an empty set shows no quick reactions.
pub fn allowed_in(chat: &Chat) -> bool {
    !matches!(
        &chat.available_reactions,
        ChatAvailableReactions::Some(some) if some.reactions.is_empty()
    )
}

/// A reaction picked on a message, from a pill or a quick reaction. `is_chosen` removes it.
#[derive(Debug)]
pub struct Pick {
    pub message_id: i64,
    pub symbol: Symbol,
    pub is_chosen: bool,
}

/// The `reaction.toggle` action of a pill or a quick reaction, its target `(message id, symbol's key, is chosen)`.
pub fn actions(emit: impl Fn(Pick) + 'static) -> gio::SimpleActionGroup {
    let parameter_type = <(i64, String, bool)>::static_variant_type();
    let action = gio::SimpleAction::new("toggle", Some(&parameter_type));
    action.connect_activate(move |_, parameter| {
        let Some((message_id, key, is_chosen)) =
            parameter.and_then(|value| value.get::<(i64, String, bool)>())
        else {
            return;
        };
        emit(Pick {
            message_id,
            symbol: Symbol::from_key(key),
            is_chosen,
        });
    });

    let group = gio::SimpleActionGroup::new();
    group.add_action(&action);
    group
}

pub async fn toggle(chat_id: i64, pick: Pick) -> Result<(), tdlib_rs::types::Error> {
    let reaction_type = pick.symbol.into_type();
    if pick.is_chosen {
        functions::remove_message_reaction(
            chat_id,
            pick.message_id,
            reaction_type,
            tdlib::client_id(),
        )
        .await
        .map(|_| ())
    } else {
        functions::add_message_reaction(
            chat_id,
            pick.message_id,
            reaction_type,
            false,
            false,
            tdlib::client_id(),
        )
        .await
        .map(|_| ())
    }
}

/// The pills under a bubble. Their buttons are kept for the next message.
pub struct Pills {
    pub root: adw::WrapBox,
    pills: Vec<Pill>,
}

struct Pill {
    button: gtk::Button,
    picture: CustomEmoji,
    label: gtk::Label,
}

impl Pill {
    fn new() -> Self {
        let picture = CustomEmoji::new(PILL_EMOJI);
        let label = gtk::Label::new(None);
        let content = gtk::Box::builder().spacing(5).build();
        content.append(picture.root());
        content.append(&label);
        let button = gtk::Button::builder()
            .css_classes(["reaction-pill"])
            .child(&content)
            .build();
        Self {
            button,
            picture,
            label,
        }
    }

    fn bind(&self, message_id: i64, reaction: Option<&Reaction>) {
        self.button.set_visible(reaction.is_some());
        let Some(reaction) = reaction else {
            self.button.set_action_name(None);
            self.picture.clear();
            return;
        };

        match &reaction.symbol {
            Symbol::Emoji(emoji) => {
                self.picture.clear();
                self.label
                    .set_label(&format!("{} {}", as_picture(emoji), reaction.count));
            }
            Symbol::Custom(id) => {
                self.picture.show(*id);
                self.label.set_label(&reaction.count.to_string());
            }
        }
        let is_custom = matches!(reaction.symbol, Symbol::Custom(_));
        self.picture.root().set_visible(is_custom);
        // The target comes first: GtkActionable checks it against the action's type.
        let target = (message_id, reaction.symbol.key(), reaction.is_chosen);
        self.button
            .set_action_target_value(Some(&target.to_variant()));
        self.button.set_action_name(Some(TOGGLE_ACTION));
        if reaction.is_chosen {
            self.button.add_css_class("chosen");
        } else {
            self.button.remove_css_class("chosen");
        }
    }
}

impl Pills {
    pub fn new() -> Self {
        let root = adw::WrapBox::builder()
            .child_spacing(4)
            .line_spacing(4)
            .margin_top(4)
            .visible(false)
            .build();
        Self {
            root,
            pills: Vec::new(),
        }
    }

    pub fn bind(&mut self, message_id: i64, reactions: &[Reaction], align: gtk::Align) {
        self.root.set_visible(!reactions.is_empty());
        self.root.set_halign(align);
        while self.pills.len() < reactions.len() {
            let pill = Pill::new();
            self.root.append(&pill.button);
            self.pills.push(pill);
        }
        for (index, pill) in self.pills.iter().enumerate() {
            pill.bind(message_id, reactions.get(index));
        }
    }
}

/// Built when the message menu opens: the chat's top reactions, one button each.
pub fn open_quick_row(popover: &gtk::Popover, slot: &gtk::Box, target: Option<(i64, i64)>) {
    let Some((chat_id, message_id)) = target else {
        return;
    };

    let (popover, slot) = (popover.downgrade(), slot.clone());
    glib::spawn_future_local(async move {
        let request = functions::get_message_available_reactions(
            chat_id,
            message_id,
            ROW_SIZE,
            tdlib::client_id(),
        );
        let Ok(AvailableReactions::AvailableReactions(available)) = tdlib::call(request).await
        else {
            return;
        };
        let is_premium = tdlib::option_bool("is_premium").await == Some(true);
        let symbols = usable(&available, is_premium);
        let has_sets = available.allow_custom_emoji && is_premium;

        for symbol in symbols.iter().take(QUICK_COUNT) {
            slot.append(&quick_button(&popover, message_id, symbol));
        }
        if symbols.len() > QUICK_COUNT || has_sets {
            slot.append(&more_button(&popover, message_id, symbols, has_sets));
        }
        slot.set_visible(slot.first_child().is_some());
    });
}

/// What the user can put on the message, the likeliest first.
fn usable(available: &tdlib_rs::types::AvailableReactions, is_premium: bool) -> Vec<Symbol> {
    let lists = [
        &available.top_reactions,
        &available.recent_reactions,
        &available.popular_reactions,
    ];
    let mut symbols = Vec::new();
    for reaction in lists.into_iter().flatten() {
        if let Some(symbol) = Symbol::of(&reaction.r#type)
            && (is_premium || !reaction.needs_premium)
            && !symbols.contains(&symbol)
        {
            symbols.push(symbol);
        }
    }
    symbols
}

/// The design's chevron at the row's end: every reaction the message takes.
fn more_button(
    menu: &glib::WeakRef<gtk::Popover>,
    message_id: i64,
    symbols: Vec<Symbol>,
    has_sets: bool,
) -> gtk::MenuButton {
    let menu = menu.clone();
    let chooser = reaction_chooser::popover(symbols, has_sets, move |chooser, symbol| {
        let target = (message_id, symbol.key(), false).to_variant();
        let _ = chooser.activate_action(TOGGLE_ACTION, Some(&target));
        if let Some(menu) = menu.upgrade() {
            menu.popdown();
        }
    });
    gtk::MenuButton::builder()
        .icon_name("ggram-down-symbolic")
        .css_classes(["flat", "reaction-more"])
        .tooltip_text(gettext("More Reactions"))
        .valign(gtk::Align::Center)
        .popover(&chooser)
        .build()
}

fn quick_button(
    popover: &glib::WeakRef<gtk::Popover>,
    message_id: i64,
    symbol: &Symbol,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["flat", "reaction-quick"])
        .build();
    match symbol {
        Symbol::Emoji(emoji) => button.set_label(&as_picture(emoji)),
        Symbol::Custom(id) => {
            let picture = CustomEmoji::new(QUICK_EMOJI);
            picture.show(*id);
            button.set_child(Some(picture.root()));
            // The picture's downloads go with the button.
            button.connect_destroy(move |_| picture.clear());
        }
    }
    button.set_action_target_value(Some(&(message_id, symbol.key(), false).to_variant()));
    button.set_action_name(Some(TOGGLE_ACTION));

    let popover = popover.clone();
    button.connect_clicked(move |_| {
        if let Some(popover) = popover.upgrade() {
            popover.popdown();
        }
    });
    button
}

/// The quick row is the menu's first item, shown only where the chat allows reactions.
pub fn menu_entry(can_react: bool) -> Option<MenuEntry> {
    can_react.then_some(MenuEntry {
        label: String::new(),
        action: "",
        target: None,
        custom: Some(QUICK_ROW),
    })
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::{AvailableReaction, AvailableReactions};

    use super::*;

    #[test]
    fn only_usable_reactions() {
        let reaction = |symbol: Symbol, needs_premium| AvailableReaction {
            r#type: symbol.into_type(),
            needs_premium,
        };
        let fire = Symbol::Emoji("🔥".into());
        let available = AvailableReactions {
            top_reactions: vec![
                reaction(fire.clone(), false),
                reaction(Symbol::Custom(7), true),
            ],
            recent_reactions: vec![reaction(fire.clone(), false)],
            popular_reactions: vec![reaction(Symbol::Custom(8), false)],
            allow_custom_emoji: false,
            are_tags: false,
            unavailability_reason: None,
        };
        assert_eq!(usable(&available, false), [fire.clone(), Symbol::Custom(8)]);
        assert_eq!(usable(&available, true).len(), 3);
        for symbol in [fire, Symbol::Custom(8)] {
            assert_eq!(Symbol::from_key(symbol.key()), symbol);
        }
    }
}
