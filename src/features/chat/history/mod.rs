use gettextrs::{gettext, ngettext};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::typed_view::list::TypedListView;
use relm4::{Component, ComponentParts, ComponentSender, RelmWidgetExt, adw, gtk};
use tdlib_rs::enums::{
    self, ChatType, InputMessageContent, MessageReplyTo, MessageSchedulingState, MessageSender,
    Messages, ReactionType, Update,
};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, FormattedText, InputMessageText, Message, TargetChatTypes};

use crate::bench;
use crate::components::badge::Badge;
use crate::components::clipboard;
use crate::components::composer::{EditTarget, ReplyTarget};
use crate::components::custom_emoji::{self, Places};
use crate::components::glide::{Glide, Step};
use crate::components::link_card::LinkCard;
use crate::components::links::{self, Person};
use crate::components::message_bubble::beside::{self, Press};
use crate::components::message_bubble::card::{self, Card};
use crate::components::message_bubble::picking::{self, PICK_ACTION, Spot};
use crate::components::message_bubble::stats::{STATS_ACTION, Stats};
use crate::components::message_bubble::{self, MessageRow, Reply, album, searched, text_selection};
use crate::components::spoiler;
use crate::components::text_blocks;
use crate::components::transition::Transition;
use crate::components::widgets::{confirm, id_actions, plain_actions};
use crate::features::bot::press::{self, Outcome, Pressed};
use crate::features::bot::{self, inline_keyboard};
use crate::features::chat::selection::Summary;
use crate::features::forward::request::forward_messages;
use crate::features::forward::{self, Forward};
use crate::features::instant_view;
use crate::features::language;
use crate::features::location;
use crate::features::media::{self, Media, MediaKind, paid, save, viewer};
use crate::features::members::sender_of;
use crate::features::picker::saving::{self, Drawing};
use crate::features::picker::{self, set_dialog};
use crate::features::player::Origin;
use crate::features::proxy;
use crate::features::reactions::{self, Pick, Reaction, Symbol};
use crate::features::report;
use crate::features::statistics;
use crate::features::telegram_link::{self, Destination};
use crate::features::transcript::{self, Transcript};
use crate::features::translate::{self, bar};
use crate::libs::day_range::DayRange;
use crate::libs::format;
use crate::libs::frame_log;
use crate::libs::tdlib::{self, TdError, call, fire};
use crate::modules::markup;
use crate::modules::rich_text;
use crate::modules::store;
use crate::modules::store::{SharedStore, Store};
use ahead::Ahead;
use arriving::{Arriving, End};
use attention::{Attention, Waiting};
use cache::HistoryCache;
use delete::DeleteChoice;
use effects::preview_effect;
use jump::Target;
use menu::MESSAGE_ACTIONS;
use older::Older;
use thread::Thread;
use translation::ChatTranslation;
use unread::{Follow, Unread};

mod ahead;
mod arriving;
mod attention;
mod cache;
mod day_menu;
mod delete;
mod edit;
mod effects;
pub mod jump;
mod live;
pub mod menu;
mod older;
mod paging;
mod reply;
mod schedule;
mod source;
mod swipe_reply;
pub mod thread;
mod time_stamp;
mod translation;
mod unread;

/// A chat TDLib answers from its database at once never flashes the placeholder bubbles.
const SKELETON_DELAY: Duration = Duration::from_millis(300);
/// The one-tap greeting an empty private chat offers.
const GREETING: &str = "👋";

struct PickDrag {
    anchor: Spot,
    is_adding: bool,
    /// What was picked before.
    before: HashSet<i64>,
}

pub struct MessageHistory {
    store: SharedStore,
    chat_id: Option<i64>,
    /// Set while only the comments of one post are shown, in their discussion group.
    thread: Option<Arc<Thread>>,
    /// Set while only the messages are shown that wait for their time.
    is_schedule: bool,
    /// Shows only the messages that it was given.
    is_fixed: bool,
    newest_comment_id: i64,
    messages: TypedListView<MessageRow, gtk::NoSelection>,
    /// The rest of a page that is on its way into the list.
    arriving: Option<Arriving>,
    ahead: Ahead,
    glide: Glide,
    older: Older,
    is_loading: bool,
    shows_skeleton: bool,
    generation: u64,
    /// Set while the first unread message of a chat that was just opened is loading.
    reveals_unread: Option<Unread>,
    /// The message below the "Unread messages" line.
    unread_line: Option<i64>,
    /// Loaded messages wait to be seen.
    has_unread: bool,
    /// Only a look at the chat: what it shows stays unread.
    is_preview: bool,
    pending_target: Option<i64>,
    has_more: bool,
    /// After jumping to an old message: newer messages exist below the loaded ones.
    has_newer: bool,
    is_at_bottom: bool,
    /// Messages that arrived while scrolled up.
    unseen_count: u32,
    waiting: Waiting,
    /// The user may see the statistics of the chat's posts.
    offers_statistics: Rc<Cell<bool>>,
    /// Messages whose effects play once they are on the screen.
    due_effects: BTreeSet<i64>,
    translation: ChatTranslation,
    /// A look at the visible rows is due.
    looks_soon: bool,
    /// Day of the topmost visible message, pinned over the list while scrolled.
    sticky_day: String,
    /// The row that `sticky_day` is from.
    top_row: glib::WeakRef<gtk::Widget>,
    /// The date clicked last.
    pressed_day: Option<DayRange>,
    cache: HistoryCache<MessageRow>,
    /// Deleted from the list, deleted in TDLib once the Undo toast ends.
    pending_delete: Option<PendingDelete>,
    /// Selection mode: the picked message ids. `None` outside selection mode.
    selection: Option<HashSet<i64>>,
    /// The message pressed last, from which Shift picks a range.
    pick_anchor: Option<Spot>,
    picking: Option<PickDrag>,
    /// The selection summary the page was last told about.
    announced_selection: Option<Summary>,
    /// Lights up once its row is loaded.
    awaits_highlight: Option<Target>,
    /// What the bot of an empty chat says about itself.
    bot_about: Option<(i64, String)>,
    lit_row: Option<i64>,
    /// The topmost message of a chat that was left while scrolled up, and how far down it was.
    left_at: HashMap<i64, (i64, f64)>,
    /// Goes back to its place once its row is loaded.
    awaits_place: Option<(i64, f64)>,
    /// Counts the highlights, so an older one's timer doesn't end a newer one.
    highlight_count: u64,
    transition: Transition,
    /// The rows in the view that the transition holds.
    seen_rows: Vec<(i64, f64)>,
    /// Counts the waits for the list to settle; a newer one ends the others.
    reveal_count: Rc<Cell<u64>>,
}

struct PendingDelete {
    chat_id: i64,
    /// One message or a whole album.
    rows: Vec<MessageRow>,
    for_everyone: bool,
}

#[derive(Debug)]
pub enum HistoryMsg {
    Open(i64),
    /// Shows the chat, but reads nothing.
    Preview(i64),
    /// The user came back to the window.
    Watched,
    /// Shows the comments of a channel post.
    OpenThread(Arc<Thread>),
    OpenSchedule(i64),
    /// These, newest first, and no others; nothing is read.
    ShowOnly {
        chat_id: i64,
        messages: Vec<Message>,
    },
    ClearSchedule,
    SendNow(i64),
    Reschedule(i64),
    RescheduleTo {
        message_id: i64,
        state: MessageSchedulingState,
    },
    /// After `Open`: goes back to where the chat was left.
    Return,
    Close,
    /// Log out: close and forget the cached history of every chat.
    Reset,
    Td(Box<Update>),
    /// Read state of the open chat changed in the store.
    ChatChanged,
    JumpTo(Target),
    HighlightEnded(u64),
    /// A click on the quote above a message.
    OpenReply(i64),
    Scrolled,
    /// The next frame has time for more of a loaded page.
    InsertSome,
    /// Bubbles were switched on or off.
    MessageStyleChanged,
    SkeletonDue(u64),
    ScrollToBottom,
    /// To the oldest message that waits.
    GoTo(Attention),
    ReadAll(Attention),
    /// At the visible rows, once they have their places.
    Look,
    Translation(bar::Action),
    LanguagePicked,
    /// The texts mark what the user searches for; empty ends it.
    Searched(String),
    Reply(i64),
    ReplyElsewhere(i64),
    Edit(i64),
    /// Or a step up when there is none to edit.
    EditLast,
    Step(Step),
    /// Replies to the message next to `from`, or to the newest one.
    StepReply {
        from: Option<i64>,
        is_older: bool,
    },
    Forward(i64),
    /// Picked in the menu: the message and the chat.
    ForwardToChat((i64, i64)),
    /// These take a sender's id.
    WriteTo(i64),
    Mention(i64),
    SearchFrom(i64),
    /// A click on a date between the messages, or on the one that stays on top.
    PressDay(day_menu::Press),
    PressStickyDay((f64, f64)),
    CopyLink(i64),
    StopPoll(i64),
    Report(i64),
    ShowStatistics(i64),
    ForwardTo {
        chat_id: i64,
        forward: Box<Forward>,
    },
    /// A double click beside a message.
    ClickBeside(i64),
    /// The button below a channel post.
    OpenComments(i64),
    /// A click on the sender's name or photo: their profile.
    OpenSender(i64),
    /// A user, or a chat that writes like one.
    OpenPerson(MessageSender),
    /// The button on a contact message.
    OpenContact(i64),
    OpenPlace(i64),
    Transcribe(i64),
    Translate(i64),
    /// The request itself failed, so there is nothing to wait for.
    NotTranscribed(i64, TdError),
    CopyTranscript(i64),
    RetractVote(i64),
    ShowProfile(Result<i64, TdError>),
    ShowChat(Result<i64, TdError>),
    Pin(i64),
    Unpin(i64),
    /// A click on a message's picture: the viewer.
    MediaUncovered(i64),
    OpenMedia(i64),
    /// A click on a card's button, or a video's: download, cancel, play or open.
    MediaAction(i64),
    /// A click on a link in a message.
    Link(String),
    PlayAt(time_stamp::Stamp),
    /// A link to Telegram leads there.
    Follow {
        uri: String,
        destination: Result<Destination, TdError>,
    },
    /// A button under a bot's message.
    PressButton(inline_keyboard::Place),
    /// One of the pictures that a message sells.
    OpenPart(i64, i32),
    Notice(String),
    /// A click on the preview of a message's link.
    OpenPreview(i64),
    /// The button of a preview that Telegram has the whole page of.
    OpenInstantView(i64),
    Copy(i64),
    /// A link or code of a text.
    CopyPart(String),
    CopyImage(i64),
    SaveAs(i64),
    SaveGif(i64),
    ToggleFavorite(i64),
    /// Of the new file for a sent message.
    CancelEdit(i64),
    MediaEditChanged {
        chat_id: i64,
        message_id: i64,
    },
    /// The sets of the custom emoji in the text.
    ShowEmojiSets(i64),
    /// Who reacted to the message and who saw it.
    ShowPerson(MessageSender),
    Delete(i64),
    ConfirmDelete {
        message_ids: Vec<i64>,
        for_everyone: bool,
    },
    UndoDelete(i64),
    /// The Undo toast ended without Undo.
    FinishDelete(i64),
    /// Quitting: the pending deletion goes through before TDLib closes.
    FlushDelete,
    /// Sends a failed outgoing message again.
    Retry(i64),
    SendGreeting,
    /// A pill or a quick reaction: adds the reaction, or removes it when chosen.
    React(Pick),
    PlayEffect(i64),
    /// Shows what an effect that was just picked looks like.
    PreviewEffect(i64),
    /// The messages with this tag.
    ShowTag(Symbol),
    NameTag(Symbol),
    /// The message menu's Select: enters selection mode with the message picked.
    Select(i64),
    /// The same on one picture of an album.
    SelectPicture(i64),
    Press(Press),
    CancelSelection,
    ForwardSelected,
    CopySelected,
    DeleteSelected,
    ConfirmDeleteSelected {
        for_everyone: bool,
    },
}

#[derive(Debug)]
pub enum HistoryOutput {
    Toast(String),
    Visit(i64),
    OpenProfile(i64),
    /// Search Saved Messages by the tag.
    ShowTag(ReactionType),
    /// A bot's command in a text was clicked.
    SendCommand(String),
    /// A link to a bot.
    StartBot {
        chat_id: i64,
        parameter: String,
        is_automatic: bool,
    },
    OpenComments {
        chat_id: i64,
        message_id: i64,
    },
    /// A message of another chat.
    OpenMessage {
        chat_id: i64,
        target: Target,
    },
    /// Out of a set opened from a message.
    Pick(picker::Pick),
    /// The message is hidden; the Undo toast decides whether it is deleted.
    DeletePending(i64),
    Reply(Box<ReplyTarget>),
    /// The reply goes to another chat, which has to open first.
    ReplyIn {
        chat_id: i64,
        target: Box<ReplyTarget>,
    },
    ForwardIn {
        chat_id: i64,
        forward: Box<Forward>,
    },
    /// A text for the message box, of the open chat when none is named.
    Write {
        chat_id: Option<i64>,
        text: String,
    },
    /// Someone's user id.
    Mention(i64),
    SearchFrom(MessageSender),
    Edit(Box<EditTarget>),
    Pin(i64),
    Unpin(i64),
    PinChanged,
    PinnedDeleted(Vec<i64>),
    /// `None` for a chat that needs no translation.
    Translation(Option<bar::Offer>),
    /// `None` once selection mode ends.
    Selection(Option<Summary>),
}

#[derive(Debug)]
pub enum HistoryCmd {
    React(Pick),
    History {
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
    },
    LocalHistory {
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
    },
    SyncHistory {
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
    },
    /// TDLib has these older messages at hand from now on.
    Ahead {
        generation: u64,
        ids: Vec<i64>,
    },
    /// A newer page after a jump, newest first.
    Newer {
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
    },
    Around {
        chat_id: i64,
        generation: u64,
        target_id: i64,
        messages: Vec<Message>,
    },
    LocalAround {
        chat_id: i64,
        generation: u64,
        target_id: i64,
        messages: Vec<Message>,
    },
    SyncAround {
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
    },
    PlayAt {
        message: Box<Message>,
        start: Duration,
    },
    ReplyLoaded {
        chat_id: i64,
        message_id: i64,
        replied: Box<Message>,
    },
    OpenMessage {
        chat_id: i64,
        target: Target,
    },
    Waiting {
        chat_id: i64,
        kind: Attention,
        message_ids: Vec<i64>,
    },
    Translated {
        /// Chat, message and language.
        key: (i64, i64, String),
        original: String,
        result: Result<FormattedText, TdError>,
    },
    DeleteChoice(DeleteChoice),
    /// Scheduled messages of the chat got another time.
    ScheduleChanged(i64),
    ReplyElsewhere(Box<ReplyTarget>),
    Edit {
        chat_id: i64,
        target: Box<EditTarget>,
    },
    BotAbout {
        bot_id: i64,
        text: String,
    },
    /// The path of a picture to copy.
    Image(String),
    /// To the message that the user copies.
    MessageLink(String),
    Notice(String),
    Failed(String),
    Done,
}

#[relm4::component(pub)]
impl Component for MessageHistory {
    type Init = SharedStore;
    type Input = HistoryMsg;
    type Output = HistoryOutput;
    type CommandOutput = HistoryCmd;

    view! {
        gtk::Overlay {
            add_css_class: "messages",

        #[local_ref]
        transition -> Transition {},

        add_overlay = &gtk::Label {
            add_css_class: "day-separator",
            add_css_class: "sticky-day",
            set_halign: gtk::Align::Center,
            set_valign: gtk::Align::Start,
            set_cursor_from_name: Some("pointer"),
            add_controller = gtk::GestureClick {
                connect_released[sender] => move |click, _, x, y| {
                    if let Some(place) = message_bubble::place_in_history(click, x, y) {
                        sender.input(HistoryMsg::PressStickyDay(place));
                    }
                },
            },
            #[watch]
            set_label: &model.sticky_day,
            #[watch]
            set_visible: !model.sticky_day.is_empty(),
        },

        add_overlay = &gtk::Box {
            add_css_class: "skeleton",
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 8,
            set_valign: gtk::Align::End,
            set_margin_start: 12,
            set_margin_end: 12,
            set_margin_bottom: 12,
            set_can_target: false,
            #[watch]
            set_visible: model.shows_skeleton && model.messages.is_empty(),

            gtk::Box {
                add_css_class: "skeleton-bubble",
                add_css_class: "incoming",
                set_halign: gtk::Align::Start,
                set_size_request: (240, 44),
            },
            gtk::Box {
                add_css_class: "skeleton-bubble",
                add_css_class: "outgoing",
                #[watch]
                set_halign: message_bubble::own_align(),
                set_size_request: (160, 36),
            },
            gtk::Box {
                add_css_class: "skeleton-bubble",
                add_css_class: "incoming",
                set_halign: gtk::Align::Start,
                set_size_request: (300, 60),
            },
            gtk::Box {
                add_css_class: "skeleton-bubble",
                add_css_class: "outgoing",
                #[watch]
                set_halign: message_bubble::own_align(),
                set_size_request: (200, 36),
            },
        },

        add_overlay = &adw::StatusPage {
            #[watch]
            set_title: &model.greeting().0,
            #[watch]
            set_description: Some(&model.greeting().1),
            #[watch]
            set_visible: model.shows_greeting(),

            gtk::Button {
                set_label: GREETING,
                set_tooltip_text: Some(&gettext("Say Hello")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Say Hello"))],
                add_css_class: "pill",
                #[watch]
                set_visible: !model.is_bot_chat() && !model.is_schedule,
                connect_clicked => HistoryMsg::SendGreeting,
            },
        },

        add_overlay = &gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 4,
            set_halign: gtk::Align::End,
            set_valign: gtk::Align::End,
            set_margin_all: 16,

        #[local_ref]
        reactions_button -> gtk::Overlay {
            #[watch]
            set_visible: !model.waiting.of(Attention::Reaction).is_empty(),

            add_overlay = &Badge {
                set_halign: gtk::Align::Center,
                set_valign: gtk::Align::Start,
                set_can_target: false,
                #[watch]
                set_count: model.waiting.of(Attention::Reaction).len() as i32,
            },
        },

        #[local_ref]
        mentions_button -> gtk::Overlay {
            #[watch]
            set_visible: !model.waiting.of(Attention::Mention).is_empty(),

            add_overlay = &Badge {
                set_halign: gtk::Align::Center,
                set_valign: gtk::Align::Start,
                set_can_target: false,
                #[watch]
                set_count: model.waiting.of(Attention::Mention).len() as i32,
            },
        },

        gtk::Overlay {
            #[watch]
            set_visible: !model.is_at_bottom || model.has_newer,

            gtk::Button {
                set_icon_name: "ggram-down-symbolic",
                set_tooltip_text: Some(&gettext("Scroll to Bottom")),
                update_property: &[gtk::accessible::Property::Label(&gettext("Scroll to Bottom"))],
                add_css_class: "circular",
                add_css_class: "jump-button",
                set_margin_top: 8,
                connect_clicked => HistoryMsg::ScrollToBottom,
            },

            add_overlay = &Badge {
                set_halign: gtk::Align::Center,
                set_valign: gtk::Align::Start,
                set_can_target: false,
                #[watch]
                set_count: model.unseen_count as i32,
            },
        },
        },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let scroller = &gtk::ScrolledWindow::builder()
            .css_classes(["history-scroller"])
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .margin_bottom(12)
            .build();
        let model = MessageHistory {
            store,
            chat_id: None,
            thread: None,
            is_schedule: false,
            is_fixed: false,
            newest_comment_id: 0,
            messages: TypedListView::new(),
            arriving: None,
            ahead: Ahead::default(),
            glide: Glide::install(scroller),
            older: Older::default(),
            is_loading: false,
            shows_skeleton: false,
            generation: 0,
            reveals_unread: None,
            unread_line: None,
            has_unread: false,
            is_preview: false,
            pending_target: None,
            has_more: true,
            has_newer: false,
            is_at_bottom: true,
            unseen_count: 0,
            waiting: Waiting::default(),
            offers_statistics: Rc::default(),
            due_effects: BTreeSet::new(),
            translation: ChatTranslation::default(),
            looks_soon: false,
            sticky_day: String::new(),
            top_row: glib::WeakRef::new(),
            pressed_day: None,
            cache: HistoryCache::default(),
            pending_delete: None,
            selection: None,
            pick_anchor: None,
            picking: None,
            announced_selection: None,
            awaits_highlight: None,
            bot_about: None,
            lit_row: None,
            left_at: HashMap::new(),
            awaits_place: None,
            highlight_count: 0,
            transition: Transition::new(scroller),
            seen_rows: Vec::new(),
            reveal_count: Rc::default(),
        };
        let message_list = &model.messages.view;
        message_list.add_css_class("messages");
        // Width limit around the whole list (not a Clamp per row): rows
        // stay simple and wide windows resize without re-wrapping text.
        let column = adw::ClampScrollable::builder()
            .maximum_size(message_bubble::column_width())
            // Its full width until the limit, or the edges would drift away from the header's.
            .tightening_threshold(message_bubble::column_width())
            .child(message_list)
            .build();
        scroller.set_child(Some(&column));
        let transition = &model.transition;
        let reactions_button = &attention::button(Attention::Reaction, &sender);
        let mentions_button = &attention::button(Attention::Mention, &sender);
        let widgets = view_output!();

        let pick_sender = sender.clone();
        beside::install(scroller, message_list, move |press| {
            pick_sender.input(HistoryMsg::Press(press));
        });
        swipe_reply::install(scroller, message_list);
        unread::follow_window(message_list, &sender);
        let scroll_sender = sender.clone();
        scroller
            .vadjustment()
            .connect_value_changed(move |_| scroll_sender.input(HistoryMsg::Scrolled));
        let transition = model.transition.clone();
        model.glide.keep_end(move || transition.is_held());
        let emit = {
            let sender = sender.clone();
            move |msg| sender.input(msg)
        };
        store::share(&model.store);
        let actions = id_actions(MESSAGE_ACTIONS, emit);
        let link = gio::SimpleAction::new("link", Some(glib::VariantTy::STRING));
        let link_sender = sender.clone();
        link.connect_activate(move |_, uri| {
            if let Some(uri) = uri.and_then(|value| value.get::<String>()) {
                link_sender.input(HistoryMsg::Link(uri));
            }
        });
        actions.add_action(&link);
        let name = menu::COPY_PART.trim_start_matches("msg.");
        let copy_part = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        let copy_sender = sender.clone();
        copy_part.connect_activate(move |_, text| {
            if let Some(text) = text.and_then(|value| value.get::<String>()) {
                copy_sender.input(HistoryMsg::CopyPart(text));
            }
        });
        actions.add_action(&copy_part);
        let target = <(i64, i64)>::static_variant_type();
        let forward_to = gio::SimpleAction::new("forward-to", Some(&target));
        let forward_sender = sender.clone();
        forward_to.connect_activate(move |_, target| {
            if let Some(target) = target.and_then(glib::Variant::get) {
                forward_sender.input(HistoryMsg::ForwardToChat(target));
            }
        });
        actions.add_action(&forward_to);
        let press_day =
            gio::SimpleAction::new("press-day", Some(&day_menu::Press::static_variant_type()));
        let day_sender = sender.clone();
        press_day.connect_activate(move |_, press| {
            if let Some(press) = press.and_then(glib::Variant::get) {
                day_sender.input(HistoryMsg::PressDay(press));
            }
        });
        actions.add_action(&press_day);
        let stamp = time_stamp::Stamp::static_variant_type();
        let play_at = gio::SimpleAction::new("play-at", Some(&stamp));
        let play_sender = sender.clone();
        play_at.connect_activate(move |_, stamp| {
            if let Some(stamp) = stamp.and_then(glib::Variant::get) {
                play_sender.input(HistoryMsg::PlayAt(stamp));
            }
        });
        actions.add_action(&play_at);
        let place = <inline_keyboard::Place>::static_variant_type();
        let press = gio::SimpleAction::new("press-button", Some(&place));
        let press_sender = sender.clone();
        press.connect_activate(move |_, place| {
            if let Some(place) = place.and_then(glib::Variant::get) {
                press_sender.input(HistoryMsg::PressButton(place));
            }
        });
        actions.add_action(&press);
        let part = gio::SimpleAction::new("open-part", Some(&<(i64, i32)>::static_variant_type()));
        let part_sender = sender.clone();
        part.connect_activate(move |_, part| {
            if let Some((message_id, index)) = part.and_then(glib::Variant::get) {
                part_sender.input(HistoryMsg::OpenPart(message_id, index));
            }
        });
        actions.add_action(&part);
        let notice = gio::SimpleAction::new("notice", Some(glib::VariantTy::STRING));
        let notice_sender = sender.clone();
        notice.connect_activate(move |_, text| {
            if let Some(text) = text.and_then(glib::Variant::get) {
                notice_sender.input(HistoryMsg::Notice(text));
            }
        });
        actions.add_action(&notice);
        root.insert_action_group("msg", Some(&actions));
        let attention_sender = sender.clone();
        root.insert_action_group(
            "attention",
            Some(&plain_actions(attention::ACTIONS, move |msg| {
                attention_sender.input(msg)
            })),
        );
        root.insert_action_group(
            "reaction",
            Some(&reactions::actions(move |event| {
                sender.input(match event {
                    reactions::Event::Toggle(pick) => HistoryMsg::React(pick),
                    reactions::Event::Filter(tag) => HistoryMsg::ShowTag(tag),
                    reactions::Event::Name(tag) => HistoryMsg::NameTag(tag),
                });
            })),
        );

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: HistoryMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        let _step = frame_log::step("history");
        // Fires for every scrolled pixel: re-render only when the view state changes.
        if let HistoryMsg::Scrolled = msg {
            if self.on_scroll(&sender) {
                self.update_view(widgets, sender);
            }
            return;
        }
        if let HistoryMsg::InsertSome = msg {
            return self.insert_some(&sender);
        }
        if self.needs_all_rows(&msg) {
            self.settle();
        }

        match msg {
            HistoryMsg::Open(chat_id) => {
                self.open(chat_id, &sender);
                self.load_bot_about(chat_id, &sender);
            }
            HistoryMsg::Preview(chat_id) => {
                self.is_preview = true;
                self.open(chat_id, &sender);
            }
            HistoryMsg::OpenThread(thread) => self.open_thread(thread, &sender),
            HistoryMsg::OpenSchedule(chat_id) => self.open_schedule(chat_id, &sender),
            HistoryMsg::ShowOnly { chat_id, messages } => {
                self.show_only(chat_id, &messages, &sender);
            }
            HistoryMsg::ClearSchedule => self.ask_clear_schedule(root, &sender),
            HistoryMsg::SendNow(message_id) => self.send_now(message_id, &sender),
            HistoryMsg::Reschedule(message_id) => self.ask_reschedule(message_id, root, &sender),
            HistoryMsg::RescheduleTo { message_id, state } => {
                self.reschedule(message_id, state, &sender)
            }
            HistoryMsg::Return => self.return_to_place(&sender),
            HistoryMsg::Close => self.close(&sender),
            HistoryMsg::Reset => {
                self.close(&sender);
                self.cache.clear();
                self.left_at.clear();
            }
            HistoryMsg::Td(update) => self.apply(*update, &sender),
            HistoryMsg::ChatChanged => {
                self.refresh_receipts();
                self.refresh_tags();
                self.look_for_statistics();
            }
            HistoryMsg::Scrolled | HistoryMsg::InsertSome => {}
            HistoryMsg::MessageStyleChanged => {
                text_selection::clear();
                self.refresh_shown_colors();
                let column = self.messages.view.parent();
                if let Some(column) = column.and_downcast::<adw::ClampScrollable>() {
                    column.set_maximum_size(message_bubble::column_width());
                    column.set_tightening_threshold(message_bubble::column_width());
                }
                // Setting the factory again makes every row anew; the list keeps its place.
                let list = &self.messages.view;
                let factory = list.factory();
                list.set_factory(None::<&gtk::ListItemFactory>);
                list.set_factory(factory.as_ref());
                self.older.show(list, false);
                self.show_older();
            }
            HistoryMsg::SkeletonDue(generation) => {
                self.shows_skeleton =
                    generation == self.generation && self.is_loading && self.messages.is_empty();
            }
            HistoryMsg::JumpTo(target) => self.show_message(target, &sender),
            HistoryMsg::HighlightEnded(count) => {
                if count == self.highlight_count {
                    self.end_highlight();
                }
            }
            HistoryMsg::OpenReply(message_id) => self.open_reply(message_id, &sender),
            HistoryMsg::ScrollToBottom => self.jump_to_latest(&sender),
            HistoryMsg::GoTo(kind) => self.go_to(kind, &sender),
            HistoryMsg::ReadAll(kind) => self.read_all(kind),
            HistoryMsg::Look => {
                self.looks_soon = false;
                self.see_waiting();
                self.play_due_effects(root);
                self.read_at_bottom();
                self.find_language();
                self.translate_visible(&sender);
            }
            HistoryMsg::Watched => self.look_soon(&sender),
            HistoryMsg::Translation(action) => self.act_on_translation(action, root, &sender),
            HistoryMsg::LanguagePicked => self.change_language(),
            HistoryMsg::Searched(query) => {
                if let Some(chat_id) = self.chat_id {
                    searched::set(chat_id, &query);
                    self.redraw_texts(None);
                }
            }
            HistoryMsg::Reply(message_id) => self.start_reply(message_id, &sender),
            HistoryMsg::ReplyElsewhere(message_id) => self.ask_reply_elsewhere(message_id, &sender),
            HistoryMsg::Edit(message_id) => self.start_edit(message_id, &sender),
            HistoryMsg::EditLast => self.edit_last(&sender),
            HistoryMsg::Step(step) => self.glide.step(step),
            HistoryMsg::StepReply { from, is_older } => self.step_reply(from, is_older, &sender),
            HistoryMsg::Forward(message_id) => {
                self.pick_forward_target(self.album_ids(message_id), root, &sender)
            }
            HistoryMsg::ForwardToChat((message_id, chat_id)) => {
                self.forward_to(message_id, chat_id, &sender)
            }
            HistoryMsg::WriteTo(user_id) => self.open_user(user_id, HistoryMsg::ShowChat, &sender),
            HistoryMsg::Mention(id) => {
                let _ = sender.output(HistoryOutput::Mention(id));
            }
            HistoryMsg::SearchFrom(id) => {
                let _ = sender.output(HistoryOutput::SearchFrom(sender_of(id)));
            }
            HistoryMsg::PressDay(press) => self.press_day(press, root, &sender),
            HistoryMsg::PressStickyDay(place) => self.press_sticky_day(place, root, &sender),
            HistoryMsg::CopyLink(message_id) => self.copy_link(message_id, &sender),
            HistoryMsg::StopPoll(message_id) => self.ask_stop_poll(message_id, root),
            HistoryMsg::Report(message_id) => {
                if let Some(chat_id) = self.chat_id {
                    let output = sender.output_sender().clone();
                    report::present(
                        root,
                        chat_id,
                        self.album_ids(message_id),
                        move |_, notice| {
                            output.emit(HistoryOutput::Toast(notice));
                        },
                    );
                }
            }
            HistoryMsg::ShowStatistics(message_id) => {
                self.show_statistics(message_id, root, &sender);
            }
            HistoryMsg::ForwardTo { chat_id, forward } => {
                self.end_selection();
                let _ = sender.output(HistoryOutput::ForwardIn { chat_id, forward });
            }
            HistoryMsg::ClickBeside(message_id) => self.click_beside(message_id, &sender),
            HistoryMsg::OpenContact(message_id) => self.open_contact(message_id, &sender),
            HistoryMsg::OpenPlace(message_id) => self.open_place(message_id, root),
            HistoryMsg::Transcribe(message_id) => self.transcribe(message_id, &sender),
            HistoryMsg::Translate(message_id) => self.translate(message_id, root),
            HistoryMsg::NotTranscribed(message_id, error) => {
                self.update_row(message_id, |row| row.is_transcript_open = false);
                let _ = sender.output(HistoryOutput::Toast(error.to_string()));
            }
            HistoryMsg::CopyTranscript(message_id) => {
                if let Some((_, row)) = self.find_row(message_id)
                    && let Some(text) = transcript::text_to_copy(&row)
                {
                    root.clipboard().set_text(text);
                    let _ = sender.output(HistoryOutput::Toast(gettext("Text copied")));
                }
            }
            HistoryMsg::RetractVote(message_id) => self.retract_vote(message_id),
            HistoryMsg::OpenComments(message_id) => {
                if let (None, Some(chat_id)) = (&self.selection, self.chat_id) {
                    let _ = sender.output(HistoryOutput::OpenComments {
                        chat_id,
                        message_id,
                    });
                }
            }
            HistoryMsg::OpenSender(message_id) => self.open_sender(message_id, &sender),
            HistoryMsg::OpenPerson(person) => self.show_person(person, &sender),
            HistoryMsg::ShowProfile(Ok(chat_id)) => self.show_profile(chat_id, &sender),
            HistoryMsg::ShowChat(Ok(chat_id)) => {
                let _ = sender.output(HistoryOutput::Visit(chat_id));
            }
            HistoryMsg::ShowProfile(Err(error)) | HistoryMsg::ShowChat(Err(error)) => {
                let _ = sender.output(HistoryOutput::Toast(error.to_string()));
            }
            HistoryMsg::Pin(message_id) => {
                let _ = sender.output(HistoryOutput::Pin(message_id));
            }
            HistoryMsg::Unpin(message_id) => {
                let _ = sender.output(HistoryOutput::Unpin(message_id));
            }
            // Starts the time of a photo that deletes itself.
            HistoryMsg::MediaUncovered(message_id) => {
                if let Some(chat_id) = self.chat_id {
                    let id = tdlib::client_id();
                    fire(functions::open_message_content(chat_id, message_id, id));
                }
            }
            HistoryMsg::OpenMedia(message_id) => self.open_media(message_id, root, &sender),
            HistoryMsg::MediaAction(message_id) => self.media_action(message_id, root),
            HistoryMsg::OpenPreview(message_id) => self.open_preview(message_id, root, &sender),
            HistoryMsg::OpenInstantView(message_id) => self.open_instant_view(message_id, root),
            HistoryMsg::Link(uri) => self.open_link(&uri, root, &sender),
            HistoryMsg::PlayAt(stamp) => self.play_at(stamp, root, &sender),
            HistoryMsg::Follow { uri, destination } => match destination {
                Ok(destination) => self.follow(&uri, destination, root, &sender),
                Err(error) => {
                    let _ = sender.output(HistoryOutput::Toast(error.to_string()));
                }
            },
            HistoryMsg::PressButton(place) => self.press_button(place, root, &sender),
            HistoryMsg::OpenPart(message_id, index) => {
                self.open_paid(message_id, index as usize, root, &sender);
            }
            HistoryMsg::Notice(text) => {
                let _ = sender.output(HistoryOutput::Toast(text));
            }
            HistoryMsg::ShowEmojiSets(message_id) => {
                if let Some((_, row)) = self.find_row(message_id) {
                    let sets = custom_emoji::sets_in(&row.shown_formatted());
                    let (on_pick, on_error) = set_handlers(&sender);
                    set_dialog::present_all(root, sets, on_pick, on_error);
                }
            }
            HistoryMsg::ShowPerson(person) => self.show_person(person, &sender),
            HistoryMsg::SaveGif(message_id) => {
                if let Some(media) = self.media_of(message_id) {
                    picker::save_gif(&media.file);
                    let _ = sender.output(HistoryOutput::Toast(gettext("GIF saved")));
                }
            }
            HistoryMsg::ToggleFavorite(message_id) => self.toggle_favorite(message_id, &sender),
            HistoryMsg::CancelEdit(message_id) => self.cancel_edit(message_id, &sender),
            HistoryMsg::MediaEditChanged {
                chat_id,
                message_id,
            } => {
                if self.chat_id == Some(chat_id) {
                    self.update_row(message_id, |_| {});
                }
            }
            HistoryMsg::CopyPart(text) => {
                root.clipboard().set_text(&text);
                let _ = sender.output(HistoryOutput::Toast(gettext("Text copied")));
            }
            HistoryMsg::CopyImage(message_id) => self.copy_image(message_id, &sender),
            HistoryMsg::SaveAs(message_id) => self.save_as(message_id, root, &sender),
            HistoryMsg::Copy(message_id) => self.copy(message_id, root, &sender),
            HistoryMsg::Delete(message_id) => {
                self.ask_delete(self.album_ids(message_id), false, &sender)
            }
            HistoryMsg::ConfirmDelete {
                message_ids,
                for_everyone,
            } => self.hide_for_delete(message_ids, for_everyone, &sender),
            HistoryMsg::UndoDelete(message_id) => self.undo_delete(message_id),
            HistoryMsg::FinishDelete(message_id) => self.finish_delete_of(message_id, &sender),
            HistoryMsg::FlushDelete => self.finish_delete(&sender),
            HistoryMsg::Retry(message_id) => self.retry(message_id, &sender),
            HistoryMsg::SendGreeting => self.send_greeting(&sender),
            HistoryMsg::React(pick) => self.react(pick, root, &sender),
            HistoryMsg::PlayEffect(message_id) => self.play_effect(message_id, root),
            HistoryMsg::PreviewEffect(effect_id) => preview_effect(effect_id, root),
            HistoryMsg::ShowTag(tag) => {
                if self.may_use_tags(&sender) {
                    let _ = sender.output(HistoryOutput::ShowTag(tag.into_type()));
                }
            }
            HistoryMsg::NameTag(tag) => self.name_tag(tag, root, &sender),
            HistoryMsg::Select(message_id) => self.select(Spot {
                message_id,
                is_picture: false,
            }),
            HistoryMsg::SelectPicture(message_id) => self.select(Spot {
                message_id,
                is_picture: true,
            }),
            HistoryMsg::Press(press) => self.press(press),
            HistoryMsg::CancelSelection => self.end_selection(),
            HistoryMsg::ForwardSelected => {
                self.pick_forward_target(self.picked_ids(), root, &sender)
            }
            HistoryMsg::CopySelected => {
                self.copy_selected(root, &sender);
                self.end_selection();
            }
            HistoryMsg::DeleteSelected => self.ask_delete(self.picked_ids(), true, &sender),
            HistoryMsg::ConfirmDeleteSelected { for_everyone } => {
                self.delete_selected(for_everyone, &sender)
            }
        }

        self.announce_selection(&sender);
        self.announce_translation(&sender);
        self.show_older();
        self.update_view(widgets, sender);
    }

    fn update_cmd(&mut self, cmd: HistoryCmd, sender: ComponentSender<Self>, root: &Self::Root) {
        let _step = frame_log::step("page");
        // The replied messages of a page follow right behind it.
        if !matches!(cmd, HistoryCmd::ReplyLoaded { .. } | HistoryCmd::Done) {
            self.settle();
        }
        match cmd {
            HistoryCmd::History {
                chat_id,
                generation,
                messages,
            } => self.prepend_history(chat_id, generation, messages, &sender),
            HistoryCmd::Ahead { generation, ids } => self.note_ahead(generation, &ids, &sender),
            HistoryCmd::Newer {
                chat_id,
                generation,
                messages,
            } => self.append_newer(chat_id, generation, messages, &sender),
            HistoryCmd::LocalHistory {
                chat_id,
                generation,
                messages,
            } => self.show_local_history(chat_id, generation, messages, &sender),
            HistoryCmd::SyncHistory {
                chat_id,
                generation,
                messages,
            } => self.merge_history(chat_id, generation, messages, &sender),
            HistoryCmd::Around {
                chat_id,
                generation,
                target_id,
                messages,
            } => self.show_around(chat_id, generation, target_id, messages, &sender),
            HistoryCmd::LocalAround {
                chat_id,
                generation,
                target_id,
                messages,
            } => self.show_local_around(chat_id, generation, target_id, messages, &sender),
            HistoryCmd::SyncAround {
                chat_id,
                generation,
                messages,
            } => self.merge_around(chat_id, generation, messages, &sender),
            HistoryCmd::PlayAt { message, start } => self.play_message_at(&message, start, root),
            HistoryCmd::ReplyLoaded {
                chat_id,
                message_id,
                replied,
            } => self.set_reply(chat_id, message_id, &replied),
            HistoryCmd::OpenMessage { chat_id, target } => {
                self.open_message(chat_id, target, &sender)
            }
            HistoryCmd::ScheduleChanged(chat_id) => self.reload_schedule(chat_id, &sender),
            HistoryCmd::Waiting {
                chat_id,
                kind,
                message_ids,
            } => {
                if self.chat_id == Some(chat_id) {
                    self.add_waiting(kind, message_ids, &sender);
                }
            }
            HistoryCmd::Translated {
                key,
                original,
                result,
            } => self.take_translation(key, original, result, &sender),
            HistoryCmd::DeleteChoice(choice) => delete::present(root, choice, &sender),
            HistoryCmd::Edit { chat_id, target } => {
                if self.chat_id == Some(chat_id) {
                    let _ = sender.output(HistoryOutput::Edit(target));
                }
            }
            HistoryCmd::ReplyElsewhere(target) => self.pick_reply_chat(*target, root, &sender),
            HistoryCmd::BotAbout { bot_id, text } => self.bot_about = Some((bot_id, text)),
            HistoryCmd::Image(path) => {
                let _ = sender.output(HistoryOutput::Toast(copy_picture(root, &path)));
            }
            HistoryCmd::MessageLink(link) => {
                root.clipboard().set_text(&link);
                let _ = sender.output(HistoryOutput::Toast(gettext("Link copied")));
            }
            HistoryCmd::React(pick) => self.react(pick, root, &sender),
            HistoryCmd::Notice(text) => {
                let _ = sender.output(HistoryOutput::Toast(text));
            }
            HistoryCmd::Failed(error) => {
                self.is_loading = false;
                let _ = sender.output(HistoryOutput::Toast(error));
            }
            HistoryCmd::Done => {}
        }
        self.show_older();
    }
}

/// Writes a question to a bot in the open chat, or in one of these kinds that the user picks.
fn ask_in(
    parent: &gtk::Overlay,
    store: &Store,
    text: String,
    elsewhere: Option<TargetChatTypes>,
    sender: &ComponentSender<MessageHistory>,
) {
    let Some(kinds) = elsewhere else {
        let _ = sender.output(HistoryOutput::Write {
            chat_id: None,
            text,
        });
        return;
    };
    let is_offered = |chat: &Chat| match &chat.r#type {
        ChatType::Private(_) if bot::is_bot(store, chat.id) => kinds.allow_bot_chats,
        ChatType::Private(_) => kinds.allow_user_chats,
        ChatType::Supergroup(group) if group.is_channel => kinds.allow_channel_chats,
        ChatType::Supergroup(_) | ChatType::BasicGroup(_) => kinds.allow_group_chats,
        ChatType::Secret(_) => false,
    };
    let sender = sender.clone();
    forward::pick_chat(
        parent,
        store,
        &gettext("Choose a Chat"),
        is_offered,
        move |id| {
            let _ = sender.output(HistoryOutput::Write {
                chat_id: Some(id),
                text: text.clone(),
            });
        },
    );
}

/// What a set opened from a message does with a pick and an error.
fn set_handlers(
    sender: &ComponentSender<MessageHistory>,
) -> (set_dialog::OnPick, set_dialog::OnError) {
    let (pick, fail) = (sender.clone(), sender.clone());
    (
        Rc::new(move |picked| {
            let _ = pick.output(HistoryOutput::Pick(picked));
        }),
        Rc::new(move |error| {
            let _ = fail.output(HistoryOutput::Toast(error));
        }),
    )
}

impl MessageHistory {
    fn open(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.close(sender);
        self.chat_id = Some(chat_id);
        self.look_for_statistics();
        self.ask_for_statistics();
        self.generation += 1;
        self.open_history(chat_id, sender);
        self.load_waiting(sender);
        self.begin_translation();
    }

    fn look_for_statistics(&self) {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        self.offers_statistics
            .set(chat.is_some_and(|chat| store.has_statistics(chat)));
    }

    /// The answer comes as an update, which reaches `look_for_statistics`.
    fn ask_for_statistics(&self) {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        if let Some(ChatType::Supergroup(group)) = chat.map(|chat| &chat.r#type) {
            fire(functions::get_supergroup_full_info(
                group.supergroup_id,
                tdlib::client_id(),
            ));
        }
    }

    fn show_statistics(
        &self,
        message_id: i64,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (person, message) = (
            sender.input_sender().clone(),
            sender.command_sender().clone(),
        );
        let leave = statistics::Leave {
            to_person: Box::new(move |id| person.emit(HistoryMsg::OpenPerson(sender_of(id)))),
            to_message: Box::new(move |chat_id, id| {
                message.emit(HistoryCmd::OpenMessage {
                    chat_id,
                    target: id.into(),
                });
            }),
        };
        statistics::present_post(root, &self.store, chat_id, message_id, leave);
    }

    fn close(&mut self, sender: &ComponentSender<Self>) {
        self.finish_delete(sender);
        self.end_selection();
        self.transition.cancel();
        spoiler::cover_all();
        text_blocks::fold_all();
        let Some(chat_id) = self.chat_id.take() else {
            return;
        };
        self.waiting = Waiting::default();
        self.due_effects.clear();
        self.pressed_day = None;
        let is_page = std::mem::take(&mut self.is_schedule) || std::mem::take(&mut self.is_fixed);
        if self.thread.take().is_some() || is_page {
            self.reset_history();
            return;
        }
        self.remember_place(chat_id);
        let misses_newer = self.waiting_beside(End::Bottom).is_some();

        // A range away from the latest message would leave a gap above the next sync page;
        // a quote still loading would stay a placeholder, its answer finds no open row.
        if !self.has_newer && !misses_newer && !self.has_pending_reply() {
            let rows = (0..self.messages.len())
                .filter_map(|position| self.row_at(position))
                .map(|row| MessageRow {
                    arrived: None,
                    starts_unread: false,
                    highlight: Rc::default(),
                    translation: Rc::default(),
                    ..row
                })
                .collect();
            self.cache.put(chat_id, rows);
        }
        self.reset_history();
    }

    fn has_pending_reply(&self) -> bool {
        (0..self.messages.len())
            .filter_map(|position| self.row_at(position))
            .any(|row| row.reply.is_some_and(|reply| reply.author.is_empty()))
    }

    fn media_of(&self, message_id: i64) -> Option<Media> {
        self.find_row(message_id)?.1.media
    }

    fn present_viewer(&self, message_id: i64, media: &Media, root: &gtk::Overlay) {
        let (Some(chat_id), Some((_, row))) = (self.chat_id, self.find_row(message_id)) else {
            return;
        };
        viewer::present(root, chat_id, message_id, media, &row.plain);
    }

    /// A click on a picture: photos and videos open in the viewer.
    fn open_media(&self, message_id: i64, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        if self.selection.is_some() {
            return;
        }
        let Some(media) = self.media_of(message_id) else {
            return self.open_preview_media(message_id, root, sender);
        };

        if self
            .find_row(message_id)
            .is_some_and(|(_, row)| !row.paid.is_empty())
        {
            return self.open_paid(message_id, 0, root, sender);
        }

        match media.kind {
            MediaKind::Sticker if media.sticker_set != 0 => {
                let (on_pick, on_error) = set_handlers(sender);
                set_dialog::present(root, media.sticker_set, Some(on_pick), on_error);
            }
            MediaKind::Sticker => {}
            MediaKind::VideoNote => self.media_action(message_id, root),
            kind if kind.is_visual() => self.present_viewer(message_id, &media, root),
            _ => self.media_action(message_id, root),
        }
    }

    fn open_paid(
        &self,
        message_id: i64,
        index: usize,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        if self.selection.is_some() {
            return;
        }
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        match row.paid.get(index) {
            Some(media) if media.kind == MediaKind::Locked => {
                sender.input(HistoryMsg::Notice(paid::unavailable()));
            }
            Some(_) => viewer::present_page(root, row.paid, index),
            None => {}
        }
    }

    /// A click on the picture of a link's preview: the photo or video that the link is about, or
    /// else the page that the picture illustrates.
    fn open_preview_media(
        &self,
        message_id: i64,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let link = self.find_row(message_id).and_then(|(_, row)| row.link);
        match link {
            Some(link) if !link.is_media_shown => self.open_preview(message_id, root, sender),
            Some(LinkCard {
                media: Some(media), ..
            }) if media.kind.is_visual() => viewer::present_page(root, vec![media], 0),
            Some(_) => self.media_action(message_id, root),
            None => {}
        }
    }

    /// A click on a link's preview.
    fn open_preview(&self, message_id: i64, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        if self.selection.is_some() {
            return;
        }
        let Some(link) = self.find_row(message_id).and_then(|(_, row)| row.link) else {
            return;
        };
        if link.skips_question && links::person(&link.url).is_none() {
            links::launch(root, &link.url);
        } else {
            self.open_link(&link.url, root, sender);
        }
    }

    fn open_instant_view(&self, message_id: i64, root: &gtk::Overlay) {
        if let Some(link) = self.find_row(message_id).and_then(|(_, row)| row.link) {
            instant_view::present(root, &link.url);
        }
    }

    /// The media's button: download, cancel the transfer, or open the finished file.
    fn media_action(&self, message_id: i64, root: &gtk::Overlay) {
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        if let Some(media) = row.media {
            let origin = self.chat_id.map(|chat_id| Origin {
                chat_id,
                message_id,
                topic: self.thread.as_ref().map(|thread| thread.topic()),
            });
            if media::press_button(&media, origin, root) {
                self.present_viewer(message_id, &media, root);
            }
        } else if let Some(media) = row.link.and_then(|link| link.media)
            && media::press_button(&media, None, root)
        {
            viewer::present_page(root, vec![media], 0);
        }
    }

    fn retract_vote(&self, message_id: i64) {
        if let Some(chat_id) = self.chat_id {
            card::set_votes(chat_id, message_id, Vec::new());
        }
    }

    fn open_contact(&self, message_id: i64, sender: &ComponentSender<Self>) {
        if let Some((_, row)) = self.find_row(message_id)
            && let Some(Card::Contact(contact)) = row.card
        {
            self.open_user(contact.user_id, HistoryMsg::ShowProfile, sender);
        }
    }

    /// Opens or closes the text of a voice message, and asks for it the first time.
    fn transcribe(&mut self, message_id: i64, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some((_, row))) = (self.chat_id, self.find_row(message_id)) else {
            return;
        };
        let is_open = row.is_transcript_open;
        let is_known = matches!(
            row.transcript,
            Some(Transcript::Pending(_) | Transcript::Text(_))
        );
        if !is_open && !is_known {
            if let Some(refusal) = transcript::refusal() {
                let _ = sender.output(HistoryOutput::Toast(refusal));
                return;
            }
            let (input, output) = (
                sender.input_sender().clone(),
                sender.output_sender().clone(),
            );
            relm4::spawn_local(async move {
                let request = functions::recognize_speech(chat_id, message_id, tdlib::client_id());
                match call(request).await {
                    Ok(_) => {
                        if let Some(remaining) = transcript::remaining() {
                            let _ = output.send(HistoryOutput::Toast(remaining));
                        }
                    }
                    Err(error) => input.emit(HistoryMsg::NotTranscribed(message_id, error)),
                }
            });
        }
        self.update_row(message_id, |row| {
            row.is_transcript_open = !is_open;
            // Asked again, so the old failure is out of date.
            if !is_known {
                row.transcript = None;
            }
        });
    }

    fn open_place(&self, message_id: i64, root: &impl IsA<gtk::Widget>) {
        if let Some((_, row)) = self.find_row(message_id)
            && let Some(Card::Place(place)) = row.card
        {
            location::preview::present(root, &place);
        }
    }

    fn open_sender(&self, message_id: i64, sender: &ComponentSender<Self>) {
        if self.selection.is_some() {
            return;
        }
        if let Some((_, row)) = self.find_row(message_id) {
            self.show_person(row.sender, sender);
        }
    }

    fn show_person(&self, person: MessageSender, sender: &ComponentSender<Self>) {
        match person {
            MessageSender::User(user) => {
                self.open_user(user.user_id, HistoryMsg::ShowProfile, sender)
            }
            MessageSender::Chat(chat) => sender.input(HistoryMsg::ShowProfile(Ok(chat.chat_id))),
        }
    }

    /// Asks for the chat with a user and hands it to `then`.
    fn open_user(
        &self,
        user_id: i64,
        then: fn(Result<i64, TdError>) -> HistoryMsg,
        sender: &ComponentSender<Self>,
    ) {
        // A private chat's id is its user's id.
        if self.store.borrow().chats.contains_key(&user_id) {
            sender.input(then(Ok(user_id)));
            return;
        }
        let sender = sender.clone();
        relm4::spawn(async move {
            let chat = call(functions::create_private_chat(
                user_id,
                false,
                tdlib::client_id(),
            ))
            .await
            .map(|enums::Chat::Chat(chat)| chat.id);
            sender.input(then(chat));
        });
    }

    fn open_link(&self, uri: &str, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        if let Some(text) = links::text_to_copy(uri) {
            root.clipboard().set_text(&text);
            let _ = sender.output(HistoryOutput::Toast(gettext("Text copied")));
            return;
        }
        if let Some(tag) = links::tag(uri) {
            return links::search_tag(root, &tag, self.chat_id);
        }
        if let Some(command) = links::command(uri) {
            let _ = sender.output(HistoryOutput::SendCommand(command));
            return;
        }
        if let Some(message_id) = links::message(uri) {
            return sender.input(HistoryMsg::JumpTo(Target::from(message_id)));
        }
        match links::person(uri) {
            Some(Person::User(user_id)) => self.open_user(user_id, HistoryMsg::ShowChat, sender),
            Some(Person::Username(name)) => {
                let sender = sender.clone();
                relm4::spawn(async move {
                    let chat = call(functions::search_public_chat(name, tdlib::client_id()))
                        .await
                        .map(|enums::Chat::Chat(chat)| chat.id);
                    sender.input(HistoryMsg::ShowChat(chat));
                });
            }
            None if links::is_telegram(uri) => {
                let (uri, sender) = (uri.to_owned(), sender.clone());
                relm4::spawn(async move {
                    let destination = telegram_link::resolve(uri.clone()).await;
                    sender.input(HistoryMsg::Follow { uri, destination });
                });
            }
            None => links::ask_to_open(root, uri),
        }
    }

    fn follow(
        &self,
        uri: &str,
        destination: Destination,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        match destination {
            Destination::Chat(chat_id) => {
                let _ = sender.output(HistoryOutput::Visit(chat_id));
            }
            Destination::Message {
                chat_id,
                message_id,
            } => {
                let target = Target::from(message_id);
                if self.chat_id == Some(chat_id) && self.thread.is_none() {
                    sender.input(HistoryMsg::JumpTo(target));
                } else {
                    let _ = sender.output(HistoryOutput::OpenMessage { chat_id, target });
                }
            }
            Destination::StartBot {
                chat_id,
                parameter,
                is_automatic,
            } => {
                let _ = sender.output(HistoryOutput::StartBot {
                    chat_id,
                    parameter,
                    is_automatic,
                });
            }
            Destination::Invite { link, info } => {
                let sender = sender.clone();
                telegram_link::ask_to_join(root, link, &info, move |joined| {
                    sender.input(match joined {
                        Ok(chat_id) => HistoryMsg::ShowChat(Ok(chat_id)),
                        Err(text) => HistoryMsg::Notice(text),
                    });
                });
            }
            Destination::Stickers(set_id) => {
                let (on_pick, on_error) = set_handlers(sender);
                set_dialog::present(root, set_id, Some(on_pick), on_error);
            }
            Destination::Proxy(found) => {
                let sender = sender.clone();
                proxy::ask_to_add(root, found, move |error| {
                    let _ = sender.output(HistoryOutput::Toast(error.to_string()));
                });
            }
            Destination::Language(info) => {
                let sender = sender.clone();
                language::link::ask_to_change(root, *info, move |text| {
                    let _ = sender.output(HistoryOutput::Toast(text));
                });
            }
            Destination::Elsewhere if links::comes_back(uri) => {
                let text = gettext("Telegnome can't open this kind of link yet");
                let _ = sender.output(HistoryOutput::Toast(text));
            }
            Destination::Elsewhere => links::ask_to_open(root, uri),
        }
    }

    fn press_button(
        &self,
        (message_id, row, column): inline_keyboard::Place,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let Some((_, message)) = self.find_row(message_id) else {
            return;
        };
        let button = message
            .buttons
            .get(row as usize)
            .and_then(|buttons| buttons.get(column as usize));
        let Some(button) = button else {
            return;
        };
        let store = self.store.borrow();
        let own_name = store.my_user().map(store::user_name);
        let pressed = Pressed {
            chat_id: message.chat_id,
            message_id,
            kind: button.r#type.clone(),
            bot_name: message.author.clone(),
            own_name: own_name.unwrap_or_default(),
            game: match &message.card {
                Some(Card::Offer(offer)) => offer.game.clone(),
                _ => None,
            },
        };
        let username = match (&message.via_bot, &message.sender) {
            (Some(username), _) => username.clone(),
            (None, MessageSender::User(user)) => {
                store.username_of(user.user_id).unwrap_or_default().into()
            }
            (None, MessageSender::Chat(_)) => String::new(),
        };
        drop(store);
        let (sender, store, parent) = (sender.clone(), self.store.clone(), root.clone());
        press::press(root.upcast_ref(), pressed, move |outcome| {
            sender.input(match outcome {
                Outcome::Toast(text) => HistoryMsg::Notice(text),
                Outcome::Link(uri) => HistoryMsg::Link(uri),
                Outcome::Ask { query, elsewhere } => {
                    let text = format!("@{username} {query}");
                    ask_in(&parent, &store.borrow(), text, elsewhere, &sender);
                    return;
                }
            });
        });
    }

    fn is_bot_chat(&self) -> bool {
        let store = self.store.borrow();
        self.chat_id.is_some_and(|id| bot::is_bot(&store, id))
    }

    /// The title and text of an empty chat.
    fn greeting(&self) -> (String, String) {
        if self.is_schedule {
            return (gettext("No Scheduled Messages"), String::new());
        }
        match &self.bot_about {
            Some((bot_id, text)) if self.chat_id == Some(*bot_id) => (
                gettext("What can this bot do?"),
                glib::markup_escape_text(text).into(),
            ),
            _ if self.is_bot_chat() => (gettext("No Messages Yet"), String::new()),
            _ => (
                gettext("No Messages Yet"),
                gettext("Say hello to start the conversation"),
            ),
        }
    }

    fn load_bot_about(&self, bot_id: i64, sender: &ComponentSender<Self>) {
        let is_empty_bot = {
            let store = self.store.borrow();
            let chat = store.chats.get(&bot_id);
            bot::is_bot(&store, bot_id) && chat.is_some_and(|chat| chat.last_message.is_none())
        };
        if is_empty_bot {
            sender.oneshot_command(async move {
                match bot::description(bot_id).await {
                    Some(text) => HistoryCmd::BotAbout { bot_id, text },
                    None => HistoryCmd::Done,
                }
            });
        }
    }

    /// A person's profile; a group or a channel opens itself, as in the other clients.
    fn show_profile(&self, chat_id: i64, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = store.chats.get(&chat_id) else {
            return;
        };
        let _ = sender.output(if store::is_private(chat) {
            HistoryOutput::OpenProfile(chat_id)
        } else {
            HistoryOutput::Visit(chat_id)
        });
    }

    fn pick_forward_target(
        &self,
        message_ids: Vec<i64>,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let Some(forward) = self.forward_of(message_ids) else {
            return;
        };

        let sender = sender.clone();
        let title = gettext("Forward To");
        forward::present(root, &self.store.borrow(), &title, move |chat_id| {
            sender.input(HistoryMsg::ForwardTo {
                chat_id,
                forward: Box::new(forward.clone()),
            });
        });
    }

    /// Another chat opens with the forward ready to be sent; the user's own gets it at once.
    fn forward_to(&self, message_id: i64, chat_id: i64, sender: &ComponentSender<Self>) {
        let Some(forward) = self.forward_of(self.album_ids(message_id)) else {
            return;
        };
        if chat_id != self.store.borrow().my_id() {
            let forward = Box::new(forward);
            return sender.input(HistoryMsg::ForwardTo { chat_id, forward });
        }
        sender.oneshot_command(async move {
            HistoryCmd::Notice(match forward_messages(forward, chat_id, None, None).await {
                Ok(()) => gettext("Forwarded to Saved Messages"),
                Err(error) => error.to_string(),
            })
        });
    }

    fn copy_link(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (is_thread, id) = (self.thread.is_some(), tdlib::client_id());
        sender.oneshot_command(async move {
            let empty = String::new();
            let request =
                functions::get_message_link(chat_id, message_id, 0, 0, empty, false, is_thread, id);
            match request.await {
                Ok(enums::MessageLink::MessageLink(link)) => HistoryCmd::MessageLink(link.link),
                Err(error) => HistoryCmd::Notice(error.message),
            }
        });
    }

    fn ask_stop_poll(&self, message_id: i64, root: &gtk::Overlay) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        confirm(
            root,
            &gettext("Stop Poll?"),
            &gettext(
                "If you stop this poll now, nobody will be able to vote in it anymore. This action cannot be undone.",
            ),
            &gettext("Stop Poll"),
            move || {
                let id = tdlib::client_id();
                fire(functions::stop_poll(chat_id, message_id, id));
            },
        );
    }

    fn forward_of(&self, message_ids: Vec<i64>) -> Option<Forward> {
        let rows: Vec<MessageRow> = message_ids
            .iter()
            .filter_map(|&id| Some(self.find_row(id)?.1))
            .collect();
        let first = rows.first()?;
        let captioned = rows.iter().find(|row| !row.plain.is_empty());

        let mut authors: Vec<String> = rows.iter().map(|row| self.full_name(row)).collect();
        authors.dedup();
        let is_album = first.album_id != 0 && rows.iter().all(|r| r.album_id == first.album_id);
        let mut places = Places::default();
        let markup = if rows.len() == 1 || is_album {
            let shown = captioned.unwrap_or(first);
            let text = markup::preview(shown.formatted.as_ref(), &shown.summary);
            let author = format!("{}: ", authors.join(", "));
            let start = author.len() as u32;
            places = markup::preview_places(shown.formatted.as_ref()).shifted(start);
            format!("{}{text}", glib::markup_escape_text(&author))
        } else {
            markup::preview(None, &authors.join(", "))
        };
        Some(Forward {
            from_chat_id: self.chat_id?,
            markup,
            places,
            image: first.media.clone().and_then(Media::into_preview),
            has_caption: rows
                .iter()
                .any(|row| row.media.is_some() && !row.plain.is_empty()),
            message_ids,
            ..Default::default()
        })
    }

    fn copy(&self, message_id: i64, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        if let Some(selection) = self.selection_in(message_id) {
            clipboard::copy(&root.clipboard(), selection.formatted());
            let _ = sender.output(HistoryOutput::Toast(gettext("Text copied")));
            return;
        }
        let Some(row) = self.captioned(message_id) else {
            return;
        };

        clipboard::copy(&root.clipboard(), row.drawn_formatted());
        let _ = sender.output(HistoryOutput::Toast(gettext("Message copied")));
    }

    fn translate(&self, message_id: i64, root: &gtk::Overlay) {
        if let (Some(chat_id), Some(row)) = (self.chat_id, self.captioned(message_id)) {
            translate::present(root, chat_id, row.id, &row.shown_formatted());
        }
    }

    fn save_as(&self, message_id: i64, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        if let Some(media) = &row.media {
            let output = sender.output_sender().clone();
            if media.kind == MediaKind::Sticker {
                let notify: saving::Notify =
                    Rc::new(move |notice| output.emit(HistoryOutput::Toast(notice)));
                if let Some(bubble) = self.bubble(message_id) {
                    saving::show(&bubble, &Drawing::of_media(media), &notify);
                }
                return;
            }
            save::save_as(root, media, row.date_unix, move |notice| {
                output.emit(HistoryOutput::Toast(notice));
            });
        }
    }

    fn copy_image(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(media) = self.media_of(message_id) else {
            return;
        };
        let file = media::downloads::latest(&media.file);
        sender.oneshot_command(async move {
            if file.local.is_downloading_completed {
                return HistoryCmd::Image(file.local.path);
            }
            let (priority, id) = (tdlib::PRIORITY_USER, tdlib::client_id());
            match functions::download_file(file.id, priority, 0, 0, true, id).await {
                Ok(enums::File::File(file)) => HistoryCmd::Image(file.local.path),
                Err(error) => HistoryCmd::Notice(error.message),
            }
        });
    }

    fn select(&mut self, spot: Spot) {
        let ids = self.ids_between(spot, spot);
        self.selection.get_or_insert_default().extend(ids);
        self.pick_anchor = Some(spot);
        self.show_picked();
    }

    /// A press picks or unpicks a message, and a drag does the same to all it passes. On the
    /// way back they become what they were.
    fn press(&mut self, press: Press) {
        let to = match press {
            Press::Start { spot, is_range } => {
                let before = self.selection.clone().unwrap_or_default();
                let is_picked = self
                    .ids_between(spot, spot)
                    .iter()
                    .all(|id| before.contains(id));
                let anchor = self.pick_anchor.filter(|_| is_range);
                self.picking = Some(PickDrag {
                    anchor: anchor.unwrap_or(spot),
                    is_adding: anchor.is_some() || !is_picked,
                    before,
                });
                self.pick_anchor = Some(spot);
                spot
            }
            Press::To(spot) => spot,
            Press::End => {
                self.picking = None;
                if self.selection.as_ref().is_some_and(HashSet::is_empty) {
                    self.end_selection();
                }
                return;
            }
        };
        let Some(drag) = &self.picking else {
            return;
        };

        // Between two pictures of an album, not the whole album.
        if drag.anchor.is_picture
            && !to.is_picture
            && self
                .album_ids(to.message_id)
                .contains(&drag.anchor.message_id)
        {
            return;
        }
        let passed = self.ids_between(drag.anchor, to);
        let mut picked = drag.before.clone();
        if drag.is_adding {
            picked.extend(passed);
        } else {
            picked.retain(|id| !passed.contains(id));
        }
        self.selection = Some(picked);
        self.show_picked();
    }

    /// Both messages and all between them, with the whole albums at the ends unless a single
    /// picture is meant.
    fn ids_between(&self, one: Spot, other: Spot) -> Vec<i64> {
        let run = |spot: Spot| {
            let position = self.messages.find(|row| row.id == spot.message_id)?;
            Some(if spot.is_picture {
                position..position + 1
            } else {
                self.album_run(position)
            })
        };
        let (Some(one), Some(other)) = (run(one), run(other)) else {
            return Vec::new();
        };
        (one.start.min(other.start)..one.end.max(other.end))
            .filter_map(|position| self.row_at(position))
            .map(|row| row.id)
            .collect()
    }

    fn end_selection(&mut self) {
        self.picking = None;
        self.pick_anchor = None;
        if self.selection.take().is_some() {
            self.show_picked();
        }
    }

    fn show_picked(&self) {
        picking::set(self.selection.clone());
        let view = &self.messages.view;
        std::iter::successors(view.first_child(), |item| item.next_sibling())
            .filter_map(|item| item.first_child())
            .for_each(|row| {
                let _ = row.activate_action(PICK_ACTION, None);
            });
    }

    /// The picked rows in list order, which is chronological.
    fn picked_rows(&self) -> Vec<MessageRow> {
        let Some(picked) = &self.selection else {
            return Vec::new();
        };
        (0..self.messages.len())
            .filter_map(|position| self.row_at(position))
            .filter(|row| picked.contains(&row.id))
            .collect()
    }

    fn picked_ids(&self) -> Vec<i64> {
        self.picked_rows().iter().map(|row| row.id).collect()
    }

    fn selection_summary(&self) -> Option<Summary> {
        self.selection.as_ref()?;
        let rows = self.picked_rows();
        Some(Summary {
            count: rows.len(),
            can_forward: !rows.is_empty() && rows.iter().all(|row| row.can_forward),
            can_copy: rows.iter().any(|row| !row.plain.is_empty()),
        })
    }

    fn announce_selection(&mut self, sender: &ComponentSender<Self>) {
        let summary = self.selection_summary();
        if summary != self.announced_selection {
            self.announced_selection = summary;
            let _ = sender.output(HistoryOutput::Selection(summary));
        }
    }

    fn copy_selected(&self, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        let rows = self.picked_rows();
        let text = rich_text::join(rows.iter().map(MessageRow::own_formatted), "\n\n");
        clipboard::copy(&root.clipboard(), text);
        let _ = sender.output(HistoryOutput::Toast(gettext("Messages copied")));
    }

    fn delete_selected(&mut self, for_everyone: bool, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };

        self.finish_delete(sender);
        let message_ids = self.picked_ids();
        self.end_selection();
        message_ids
            .iter()
            .for_each(|&message_id| self.remove_message(message_id));
        run(sender, async move {
            functions::delete_messages(chat_id, message_ids, for_everyone, tdlib::client_id()).await
        });
    }

    fn retry(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };

        let message_ids = self
            .album_rows(message_id)
            .iter()
            .filter(|row| row.is_failed())
            .map(|row| row.id)
            .collect();
        run(sender, async move {
            functions::resend_messages(chat_id, message_ids, None, 0, tdlib::client_id()).await
        });
    }

    fn react(&self, pick: Pick, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };

        reactions::play_effect(root, &pick);
        run(sender, reactions::toggle(chat_id, pick));
    }

    fn may_use_tags(&self, sender: &ComponentSender<Self>) -> bool {
        let is_premium = self.store.borrow().is_premium();
        if !is_premium {
            let text = gettext("Tags are available only with Premium");
            let _ = sender.output(HistoryOutput::Toast(text));
        }
        is_premium
    }

    fn name_tag(&self, tag: Symbol, root: &gtk::Overlay, sender: &ComponentSender<Self>) {
        if !self.may_use_tags(sender) {
            return;
        }
        let store = self.store.borrow();
        let kind = tag.clone().into_type();
        let name = store.saved.tag_name(&kind).unwrap_or_default().to_owned();
        drop(store);
        let output = sender.output_sender().clone();
        reactions::tags::ask_name(root, tag, &name, move |error| {
            output.emit(HistoryOutput::Toast(error));
        });
    }

    /// After a tag got another name.
    fn refresh_tags(&mut self) {
        let store = self.store.clone();
        let renamed: Vec<i64> = (0..self.messages.len())
            .filter_map(|position| self.row_at(position))
            .filter(|row| reactions::rename_tags(&mut row.reactions.clone(), &store.borrow()))
            .map(|row| row.id)
            .collect();
        for id in renamed {
            self.update_row(id, |row| {
                reactions::rename_tags(&mut row.reactions, &store.borrow());
            });
        }
    }

    fn send_greeting(&self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let content = InputMessageContent::InputMessageText(InputMessageText {
            text: FormattedText {
                text: GREETING.into(),
                entities: Vec::new(),
            },
            link_preview_options: None,
            clear_draft: false,
        });

        run(sender, async move {
            functions::send_message(chat_id, None, None, None, content, tdlib::client_id()).await
        });
    }

    /// An empty private chat, answered by TDLib: the greeting replaces the placeholders.
    fn shows_greeting(&self) -> bool {
        let is_private = self.chat_id.is_some_and(|id| {
            self.store
                .borrow()
                .chats
                .get(&id)
                .is_some_and(store::is_private)
        });
        (is_private || self.is_schedule)
            && paging::answered_empty(self.messages.len(), self.is_loading, self.has_more)
    }
}

/// The bound row widget under `widget`: the child of the list item cell, a direct
/// child of the list view.
fn row_root(widget: &gtk::Widget, view: &gtk::ListView) -> Option<gtk::Widget> {
    let mut cell = widget.clone();
    loop {
        let parent = cell.parent()?;
        if parent == *view.upcast_ref::<gtk::Widget>() {
            return cell.first_child();
        }
        cell = parent;
    }
}

/// Returns what to tell the user.
fn copy_picture(root: &gtk::Overlay, path: &str) -> String {
    match gdk::Texture::from_filename(path) {
        Ok(texture) => {
            root.clipboard().set_texture(&texture);
            gettext("Image copied")
        }
        Err(error) => error.message().to_owned(),
    }
}

/// Fires a request whose only interesting result is an error.
fn run<T: Send + 'static>(
    sender: &ComponentSender<MessageHistory>,
    request: impl Future<Output = Result<T, tdlib_rs::types::Error>> + Send + 'static,
) {
    sender.oneshot_command(async move {
        match request.await {
            Ok(_) => HistoryCmd::Done,
            Err(error) => HistoryCmd::Failed(error.message),
        }
    });
}
