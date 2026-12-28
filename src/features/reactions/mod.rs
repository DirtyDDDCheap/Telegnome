mod effect;
pub mod tags;

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib, graphene};
use relm4::{adw, gtk};
use tdlib_rs::enums::{
    AvailableReactions, ChatAvailableReactions, ChatType, MessageSender, ReactionType,
};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Chat, MessageInteractionInfo, MessageReaction, MessageReactions, MessageSenderUser,
    ReactionTypeCustomEmoji, ReactionTypeEmoji,
};

use crate::components::custom_emoji::CustomEmoji;
use crate::components::faces::{self, Face, MAX_FACES};
use crate::components::name_tag;
use crate::components::new_row::part;
use crate::features::picker::reaction_chooser;
use crate::features::readers;
use crate::libs::emoji::as_picture;
use crate::libs::tdlib;
use crate::modules::permissions::is_channel;
use crate::modules::store::Store;
pub use effect::play as play_effect;

const QUICK_COUNT: usize = 6;
const ROW_SIZE: i32 = 8;
const TOGGLE_ACTION: &str = "reaction.toggle";
const FILTER_ACTION: &str = "reaction.filter";
const NAME_ACTION: &str = "reaction.name";
const PILL_EMOJI: i32 = 18;
const PILL_FACE: i32 = 20;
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
    pub fn of(kind: &ReactionType) -> Option<Self> {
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

    pub fn into_type(self) -> ReactionType {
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
    /// Everybody behind the reaction, in place of the count; empty where the count shows.
    pub faces: Vec<Face>,
    /// Telegram tells who left it.
    pub has_list: bool,
    /// In Saved Messages, where a click looks for others with it.
    pub is_tag: bool,
    /// The name that the user gave the tag, or an empty text.
    pub tag_name: String,
}

/// Paid reactions have no pill.
pub fn from_info(
    info: Option<&MessageInteractionInfo>,
    chat_id: i64,
    store: &Store,
) -> Vec<Reaction> {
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
                faces: senders_of(reaction, reactions, store.chats.get(&chat_id), store)
                    .iter()
                    .map(|sender| Face::of(store, sender))
                    .collect(),
                has_list: reactions.can_get_added_reactions,
                is_tag: reactions.are_tags,
                tag_name: tag_name(store, &reaction.r#type, reactions.are_tags),
            })
        })
        .collect()
}

fn tag_name(store: &Store, kind: &ReactionType, is_tag: bool) -> String {
    let name = store.saved.tag_name(kind).filter(|_| is_tag);
    name.unwrap_or_default().to_owned()
}

/// Takes the names that tags have now. Returns whether any changed.
pub fn rename_tags(reactions: &mut [Reaction], store: &Store) -> bool {
    let mut is_changed = false;
    for reaction in reactions.iter_mut().filter(|reaction| reaction.is_tag) {
        let name = tag_name(store, &reaction.symbol.clone().into_type(), true);
        is_changed |= name != reaction.tag_name;
        reaction.tag_name = name;
    }
    is_changed
}

/// As in Telegram for macOS: photos stand for a count while a message has few reactions and
/// everybody is known. Channels never tell.
fn senders_of(
    reaction: &MessageReaction,
    all: &MessageReactions,
    chat: Option<&Chat>,
    store: &Store,
) -> Vec<MessageSender> {
    let total: i32 = all.reactions.iter().map(|it| it.total_count).sum();
    let Some(chat) = chat.filter(|chat| !is_channel(chat)) else {
        return Vec::new();
    };
    if all.are_tags || total > MAX_FACES as i32 {
        return Vec::new();
    }

    let senders = match &chat.r#type {
        ChatType::Private(private) => {
            let user = |user_id| MessageSender::User(MessageSenderUser { user_id });
            let is_theirs = !reaction.is_chosen || reaction.total_count > 1;
            let mine = reaction.is_chosen.then(|| user(store.my_id()));
            let theirs = is_theirs.then(|| user(private.user_id));
            mine.into_iter().chain(theirs).collect()
        }
        _ => reaction.recent_sender_ids.clone(),
    };
    let is_complete = senders.len() as i32 >= reaction.total_count
        && senders
            .iter()
            .all(|sender| !store.sender_name(sender).is_empty());
    if is_complete { senders } else { Vec::new() }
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

/// What was done with a reaction of a message.
#[derive(Debug)]
pub enum Event {
    Toggle(Pick),
    /// Look for the messages with this tag.
    Filter(Symbol),
    /// Give the tag a name.
    Name(Symbol),
}

type ToEvent = fn(Pick) -> Event;

/// The actions of a pill or a quick reaction, their target `(message id, symbol's key, is chosen)`.
pub fn actions(emit: impl Fn(Event) + Clone + 'static) -> gio::SimpleActionGroup {
    let parameter_type = <(i64, String, bool)>::static_variant_type();
    let events: [(&str, ToEvent); 3] = [
        ("toggle", Event::Toggle),
        ("filter", |pick| Event::Filter(pick.symbol)),
        ("name", |pick| Event::Name(pick.symbol)),
    ];
    let group = gio::SimpleActionGroup::new();
    for (name, event) in events {
        let action = gio::SimpleAction::new(name, Some(&parameter_type));
        let emit = emit.clone();
        action.connect_activate(move |_, parameter| {
            let Some((message_id, key, is_chosen)) =
                parameter.and_then(|value| value.get::<(i64, String, bool)>())
            else {
                return;
            };
            emit(event(Pick {
                message_id,
                symbol: Symbol::from_key(key),
                is_chosen,
            }));
        });
        group.add_action(&action);
    }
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
    faces: gtk::Box,
    listed: Rc<RefCell<Option<Listed>>>,
}

/// What a right click shows.
#[derive(Clone)]
enum Listed {
    /// Who left the reaction on the message.
    People((i64, i64), Symbol),
    /// The menu of a tag, with the target for its actions.
    Tag {
        target: glib::Variant,
        has_name: bool,
    },
}

/// Nothing is claimed where nobody is told: the click is for the message then.
fn list_on_right_click(button: &gtk::Button, listed: Rc<RefCell<Option<Listed>>>) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    click.connect_pressed(move |click, _, x, y| {
        // A button would take the clicks on what hangs on it.
        let place = click.widget().and_then(|button| {
            let row = button.parent()?;
            let point = graphene::Point::new(x as f32, y as f32);
            Some((button.compute_point(&row, &point)?, row))
        });
        let listed = listed.borrow().clone();
        if let (Some((point, row)), Some(listed)) = (place, listed) {
            click.set_state(gtk::EventSequenceState::Claimed);
            let point = (f64::from(point.x()), f64::from(point.y()));
            match listed {
                Listed::People(message, symbol) => {
                    readers::popup_reaction(&row, message, symbol.into_type(), point);
                }
                Listed::Tag { target, has_name } => {
                    tags::popup_of_pill(&row, point, target, has_name);
                }
            }
        }
    });
    button.add_controller(click);
}

impl Pill {
    fn new() -> Self {
        let picture = CustomEmoji::new(PILL_EMOJI);
        let label = gtk::Label::new(None);
        let content = part().spacing(5).build();
        content.append(picture.root());
        content.append(&label);
        let faces = faces::stack();
        content.append(&faces);
        let button = gtk::Button::builder()
            .css_classes(["reaction-pill"])
            .child(&content)
            .build();
        let listed: Rc<RefCell<Option<Listed>>> = Rc::default();
        list_on_right_click(&button, listed.clone());
        Self {
            button,
            picture,
            label,
            faces,
            listed,
        }
    }

    fn bind(&self, (chat_id, message_id): (i64, i64), reaction: Option<&Reaction>) {
        self.button.set_visible(reaction.is_some());
        let target = |reaction: &Reaction| {
            (message_id, reaction.symbol.key(), reaction.is_chosen).to_variant()
        };
        let listed = reaction.and_then(|reaction| {
            if reaction.is_tag {
                return Some(Listed::Tag {
                    target: target(reaction),
                    has_name: !reaction.tag_name.is_empty(),
                });
            }
            let message = (chat_id, message_id);
            (reaction.has_list).then(|| Listed::People(message, reaction.symbol.clone()))
        });
        self.listed.replace(listed);
        let Some(reaction) = reaction else {
            self.button.set_action_name(None);
            self.picture.clear();
            return;
        };

        let has_faces = !reaction.faces.is_empty();
        let mut parts = Vec::new();
        match &reaction.symbol {
            Symbol::Emoji(emoji) => {
                self.picture.clear();
                parts.push(as_picture(emoji));
            }
            Symbol::Custom(id) => self.picture.show(*id),
        }
        if reaction.is_tag {
            parts.extend(Some(reaction.tag_name.clone()).filter(|name| !name.is_empty()));
        } else if !has_faces {
            parts.push(reaction.count.to_string());
        }
        self.label.set_label(&parts.join(" "));
        self.label.set_visible(!parts.is_empty());

        faces::fill(&self.faces, &reaction.faces, PILL_FACE);
        let names: Vec<_> = reaction.faces.iter().map(|it| it.name.as_str()).collect();
        let names = names.join(", ");
        self.button
            .set_tooltip_text(has_faces.then_some(names.as_str()));
        parts.push(names);
        self.button
            .update_property(&[gtk::accessible::Property::Label(&parts.join(" "))]);
        if has_faces {
            self.button.add_css_class("has-faces");
        } else {
            self.button.remove_css_class("has-faces");
        }
        name_tag::set(
            &self.button,
            effect::pill_name(message_id, &reaction.symbol),
        );
        let is_custom = matches!(reaction.symbol, Symbol::Custom(_));
        self.picture.root().set_visible(is_custom);
        // The target comes first: GtkActionable checks it against the action's type.
        self.button.set_action_target_value(Some(&target(reaction)));
        let action = if reaction.is_tag {
            FILTER_ACTION
        } else {
            TOGGLE_ACTION
        };
        self.button.set_action_name(Some(action));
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

    pub fn bind(&mut self, message: (i64, i64), reactions: &[Reaction], align: gtk::Align) {
        self.root.set_visible(!reactions.is_empty());
        self.root.set_halign(align);
        while self.pills.len() < reactions.len() {
            let pill = Pill::new();
            self.root.append(&pill.button);
            self.pills.push(pill);
        }
        for (index, pill) in self.pills.iter().enumerate() {
            pill.bind(message, reactions.get(index));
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

/// The quick reaction if the message takes it, or else the likeliest one.
pub async fn quick_for(chat_id: i64, message_id: i64, quick: Option<Symbol>) -> Option<Symbol> {
    let id = tdlib::client_id();
    let request = functions::get_message_available_reactions(chat_id, message_id, ROW_SIZE, id);
    let AvailableReactions::AvailableReactions(available) = tdlib::call(request).await.ok()?;
    let is_premium = tdlib::option_bool("is_premium").await == Some(true);
    let mut symbols = usable(&available, is_premium);
    let takes = |quick: &Symbol| match quick {
        Symbol::Custom(_) => available.allow_custom_emoji && is_premium,
        Symbol::Emoji(_) => symbols.contains(quick),
    };
    match quick.filter(takes) {
        Some(quick) => Some(quick),
        None if symbols.is_empty() => None,
        None => Some(symbols.swap_remove(0)),
    }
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

#[cfg(all(test, feature = "bench"))]
mod face_tests {
    use tdlib_rs::enums::Update;
    use tdlib_rs::types::{UpdateNewChat, UpdateUser};

    use super::*;
    use crate::bench::fixtures;

    /// Who stands for the counts, by reaction: (count, is mine, the last people).
    fn names(chat: Chat, reactions: &[(i32, bool, &[i64])]) -> Vec<Vec<String>> {
        let mut store = Store::default();
        for id in 1..5 {
            let user = fixtures::user(id);
            store.apply(Update::User(UpdateUser { user }));
        }
        let chat_id = chat.id;
        store.apply(Update::NewChat(UpdateNewChat { chat }));
        let user = |&user_id: &i64| MessageSender::User(MessageSenderUser { user_id });
        let reactions = reactions
            .iter()
            .map(|(total_count, is_chosen, people)| MessageReaction {
                r#type: Symbol::Emoji("🔥".into()).into_type(),
                total_count: *total_count,
                is_chosen: *is_chosen,
                used_sender_id: None,
                recent_sender_ids: people.iter().map(user).collect(),
            })
            .collect();
        let info = MessageInteractionInfo {
            reactions: Some(MessageReactions {
                reactions,
                ..Default::default()
            }),
            ..Default::default()
        };
        from_info(Some(&info), chat_id, &store)
            .into_iter()
            .map(|it| it.faces.into_iter().map(|face| face.name).collect())
            .collect()
    }

    #[test]
    fn faces_only_for_few_known_people() {
        let group = || fixtures::basic_group_chat(9);
        assert_eq!(
            names(group(), &[(2, true, &[1, 2]), (1, false, &[3])]),
            [vec!["Test User 1", "Test User 2"], vec!["Test User 3"]]
        );
        let none = Vec::<String>::new;
        // Four reactions in all, somebody missing, somebody the store doesn't know.
        assert_eq!(
            names(group(), &[(3, true, &[1, 2, 3]), (1, false, &[4])]),
            [none(), none()]
        );
        assert_eq!(names(group(), &[(2, false, &[1])]), [none()]);
        assert_eq!(names(group(), &[(1, false, &[77])]), [none()]);
        assert_eq!(
            names(fixtures::private_chat(2), &[(1, false, &[])]),
            [["Test User 2"]]
        );
    }
}
