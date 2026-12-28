pub mod attach;
mod attach_preview;
mod bots;
mod camera_dialog;
mod caption;
mod channel;
mod drafts;
mod edit;
pub mod emoji_pictures;
mod emoticons;
pub mod format;
mod gif_caption;
mod hold;
mod inline_bot;
mod inline_results;
mod join;
pub mod keep_cursor;
mod link;
pub mod paste;
mod poll_dialog;
mod record;
mod review;
pub mod rich_text;
mod send_as;
mod send_menu;
mod slow_mode;
pub mod state;
mod suggestions;
mod tray;
mod typing;
mod video_circle;

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{Component, ComponentParts, ComponentSender, RelmWidgetExt, adw, gtk};
use tdlib_rs::enums::{
    ChatType, DraftMessageContent, InputMessageContent, InputMessageReplyTo, MessageSender,
    MessageTopic, SavedMessagesTopicType, UserType,
};
use tdlib_rs::functions;
use tdlib_rs::types::{
    Animation, Chat, ChatMessageSender, ChatTypePrivate, DraftMessage, Error, FormattedText,
    ForumTopicInfo, InputMessageLocation, InputMessageText, InputTextQuote, KeyboardButton,
    LinkPreviewOptions, Location, Message, MessageSendOptions, SupergroupFullInfo,
    UpdateAvailableMessageEffects, User,
};

use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE};
use crate::components::glide::Step;
use crate::components::link_card::LinkCard;
use crate::components::message_bubble::bubble_media::{BAR_STEP, draw_waveform};
use crate::components::thumbnail::Thumbnail;
use crate::components::widgets::popup_menu;
use crate::features::article;
use crate::features::auto_delete;
use crate::features::bot::commands::{self, Command};
use crate::features::bot::reply_keyboard::{self, Keyboard, KeyboardView};
use crate::features::bot::{self, Gate};
use crate::features::chat::history::thread::Thread;
use crate::features::forward::request::forward_messages;
use crate::features::forward::{self, Forward};
use crate::features::location;
use crate::features::media::animation::set_resting;
use crate::features::media::{self, Media, Preview};
use crate::features::message_effect::chooser::Offer;
use crate::features::message_effect::{self, SharedEffect};
use crate::features::picker::{self, Pick, SharedWays};
use crate::features::player;
use crate::features::schedule::{self, Purpose, Question};
use crate::libs::emoji::as_picture;
use crate::libs::format::{format_timer, format_timer_short};
use crate::libs::recording_edit::Piece;
use crate::libs::tdlib;
use crate::libs::video_note::MAX_DURATION;
use crate::modules::chats;
use crate::modules::delivery::Delivery;
use crate::modules::markup;
use crate::modules::message_body::{self, MessageBody};
use crate::modules::permissions;
use crate::modules::preferences;
use crate::modules::store::{self, SharedStore, Store};
use attach::Attachments;
use drafts::{Draft, DraftChange, draft_change, parse_markdown};
use edit::Edit;
pub use edit::{EditTarget, MediaTarget};
use hold::Hold;
use inline_bot::{Answer, InlineBots};
use record::{ButtonMode, Recording, Take, elapsed_label};
use review::{Joined, Review};
use rich_text::RichText;
use send_as::SendAs;
pub use send_menu::Ways;
use slow_mode::SlowMode;
use state::{ComposeTarget, ComposerState, Event};
use suggestions::{Accept, Suggestion, Suggestions, Word};
use typing::Typing;
use video_circle::VideoCircle;

const LEVEL_BARS: usize = 40;

/// The message a reply answers, as the history knows it.
#[derive(Clone, Debug)]
pub struct ReplyTarget {
    pub message_id: i64,
    pub author: String,
    /// What to show of the message: its text, or else the summary.
    pub text: Option<FormattedText>,
    pub summary: String,
    /// The message's picture.
    pub image: Option<Preview>,
    pub quote: Option<InputTextQuote>,
    /// Set when the reply goes to another chat than the message's.
    pub from_chat_id: Option<i64>,
}

pub struct Composer {
    store: SharedStore,
    chat_id: Option<i64>,
    slow_mode: SlowMode,
    send_as: SendAs,
    /// The same for the picker, which outlives a chat.
    open_chat: Rc<Cell<i64>>,
    /// Made when its button is first pressed, not at startup.
    picker: Option<gtk::Popover>,
    /// The window has room for the picker beside the chat.
    can_dock: bool,
    /// What the page was told last.
    can_write: bool,
    /// Set while everything goes to the comments of a post.
    thread: Option<Arc<Thread>>,
    /// Set while everything waits for a time that the user picks.
    is_schedule: bool,
    /// How the message goes out that is sent right now.
    delivery: Delivery,
    /// Mirrors [`Composer::ways`] for the send button's menu, which must know it at once.
    ways: SharedWays,
    /// Mirrors [`Composer::file_ways`] for the menus of the picker.
    pick_ways: SharedWays,
    effects: Offer,
    text: RichText,
    state: ComposerState,
    thumbnail: Thumbnail,
    target_label: gtk::Label,
    target_emoji: EmojiLabel,
    /// Mirrors `state != Idle` for the key handler, which must answer synchronously.
    is_composing: Rc<Cell<bool>>,
    /// The one that the chat had when it was opened.
    draft: Option<Draft>,
    link: link::Draft,
    link_thumbnail: Thumbnail,
    typing: Typing,
    button: ButtonMode,
    /// The mode of `button` while there is nothing to send.
    records_video: bool,
    recorder: Option<Recording>,
    /// The recording is to be paused, not sent, once it has stopped.
    pauses: bool,
    /// What was recorded before the last pause.
    so_far: Option<Piece>,
    /// Of the paused video message.
    film_thumbnail: Option<PathBuf>,
    /// The parts of the recording are being put together.
    is_joining: bool,
    review: Review,
    /// The recording goes on only as long as the button is held down.
    is_held: bool,
    /// Mirrors `is_mic()` for the button's gesture.
    can_hold: Rc<Cell<bool>>,
    circle: VideoCircle,
    lock_hint: gtk::Box,
    /// Mirrors `recorder.is_some()` for the Escape handler on the composer box.
    is_recording: Rc<Cell<bool>>,
    levels: Rc<RefCell<VecDeque<u8>>>,
    elapsed: Duration,
    /// The parameter for a bot that a link led to, until the user starts it.
    start_parameter: Option<String>,
    /// The message with the chat's keyboard or asked reply, 0 without one.
    markup_id: i64,
    keyboard: Option<Keyboard>,
    keyboard_view: KeyboardView,
    /// The keyboards that the user has closed.
    closed_keyboards: HashSet<i64>,
    /// The message a bot wants an answer to.
    asked_reply: Option<i64>,
    /// Of the open chat's bots, once they are loaded.
    commands: Option<Vec<Command>>,
    suggestions: Option<Suggestions>,
    inline: InlineBots,
    /// Where the user brought back the characters of an emoji.
    kept_emoticon: Option<i32>,
    /// Counts the changes of the word at the cursor, so late answers don't open a list.
    word_generation: u64,
}

#[derive(Debug)]
pub enum ComposerMsg {
    Open(i64),
    OpenThread(Arc<Thread>),
    /// The open topic got another name or was closed.
    ThreadChanged(Arc<Thread>),
    OpenSchedule(i64),
    /// The button for the messages that wait for their time.
    ShowSchedule,
    EffectMenu,
    EffectPicked,
    AutoDeleteMenu,
    /// Sends what the inner message says in another way than usual.
    Deliver(Delivery, Box<ComposerMsg>),
    SendTake(Take),
    Hold(Hold),
    Close,
    ChatChanged,
    FlushDraft,
    Reply(Box<ReplyTarget>),
    Edit(Box<EditTarget>),
    /// Messages from another chat, sent after the text.
    Forward(Box<Forward>),
    /// The edited message's text goes above its media, or below.
    ToggleTextPlace,
    /// The options of the reply or forward, at a point of its bar.
    TargetMenu(f64, f64),
    ShowReplied,
    ReplyElsewhere,
    /// A reply that was begun in another chat.
    TakeReply(Box<ComposeTarget>),
    ToggleForwardSender,
    ToggleForwardCaption,
    ForwardElsewhere,
    /// Arrow up in the empty text: the user's last message.
    /// An arrow or page key while the box is empty, or the focus is elsewhere.
    Step(Step),
    Type(char),
    Paste,
    StepReply {
        is_older: bool,
    },
    Record,
    TextChanged,
    /// The links in the text are settled, unless it changed since this generation.
    PreviewLink(u64),
    DropLinkPreview,
    LinkMenu(f64, f64),
    ToggleLinkPlace,
    ToggleLinkSize,
    ChooseLink(String),
    Focus,
    Send,
    Cancel,
    /// The attach button: a menu of what can be sent.
    AttachMenu,
    PickFiles,
    Camera,
    Poll,
    Contact,
    Location,
    Article,
    /// One was sent as the reply that the chat was waiting for.
    ArticleSent(i64),
    SendContent(Box<InputMessageContent>),
    TogglePicker,
    SetDocking(bool),
    Pick(Pick),
    /// Shows picked or pasted files before they are sent.
    Preview(Vec<PathBuf>),
    SendFiles(Attachments),
    /// The send button: switches between voice and video while the composer is empty, ends a
    /// recording, sends otherwise.
    SendButton,
    CancelRecording,
    PauseRecording,
    ResumeRecording,
    ToggleMute,
    /// The chat that the saved messages came from.
    OpenSource,
    /// Opens the chat with the channel's admins.
    DirectMessages,
    Recorded(record::Event),
    Join,
    /// Starts or unblocks what the chat is with.
    PassGate,
    /// A link led to the bot of the open chat.
    OfferStart {
        parameter: String,
        is_automatic: bool,
    },
    ToggleKeyboard,
    PressKey(Box<KeyboardButton>),
    SharePhoneNumber,
    ShowCommands,
    /// A command in a message was clicked.
    SendCommand(String),
    /// The word at the cursor is settled, unless it changed since this generation.
    FindWord(u64),
    /// The same for a question to a bot.
    AskBot(u64),
    /// Whether the bot may know where the user is.
    MayLocate(bool),
    Located(Option<Location>),
    Inline(inline_results::Event),
    /// Puts this in place of what is written.
    Write(String),
    Accept(Suggestion, Accept),
    /// Of a user or a chat, by its id.
    Mention(i64),
    /// Telegram told how long a group makes its members wait.
    SlowMode {
        chat_id: i64,
        info: Box<SupergroupFullInfo>,
    },
    SendAsMenu,
    /// Another one writes in this chat from now on.
    SendAs {
        sender: MessageSender,
        is_locked: bool,
    },
    /// A message of the user arrived in the open chat.
    MessageSent,
    CountDown,
}

#[derive(Debug)]
pub enum ComposerOutput {
    Toast(String),
    /// Shows or hides the picker beside the chat.
    TogglePicker,
    /// Whether the open chat takes messages.
    CanWrite(bool),
    OpenChat(i64),
    OpenSchedule,
    StartBot {
        chat_id: i64,
        parameter: String,
    },
    EditLast,
    /// A new file for a sent message is on its way, or no more.
    MediaEditChanged {
        chat_id: i64,
        message_id: i64,
    },
    StepReply {
        from: Option<i64>,
        is_older: bool,
    },
    OpenInfo,
    /// As the back button.
    StepBack,
    Step(Step),
    /// What the picked effect looks like.
    PreviewEffect(i64),
    /// Another chat was picked for the messages.
    ForwardIn {
        chat_id: i64,
        forward: Box<Forward>,
    },
    /// Another chat was picked for the reply.
    ReplyIn {
        chat_id: i64,
        target: Box<ComposeTarget>,
    },
    /// Of the open chat, unless another is given.
    ShowMessage {
        chat_id: Option<i64>,
        message_id: i64,
    },
    /// The draft is stored (or there was none): TDLib can close.
    DraftSaved,
}

#[derive(Debug)]
pub enum ComposerCmd {
    DraftReply {
        chat_id: i64,
        reply_to: InputMessageReplyTo,
        replied: Option<Box<Message>>,
    },
    OpenChat(i64),
    PickReplyChat {
        from_chat_id: i64,
        target: Box<ComposeTarget>,
    },
    Failed(String),
    Done,
    EditDone {
        chat_id: i64,
        /// Whose file could change.
        message_id: Option<i64>,
        error: Option<String>,
    },
    DraftSaved,
    LinkPreview {
        generation: u64,
        card: Option<Box<LinkCard>>,
    },
    Markup {
        chat_id: i64,
        message_id: i64,
        request: Option<reply_keyboard::Request>,
    },
    Commands {
        chat_id: i64,
        commands: Vec<Command>,
    },
    People {
        generation: u64,
        query: String,
        /// Those that answer in any chat.
        bots: Vec<User>,
        members: Vec<User>,
    },
    Answered(Box<Answer>),
    Joined(Joined),
    Suggested {
        generation: u64,
        found: Vec<Suggestion>,
    },
    SlowMode {
        chat_id: i64,
        info: Box<SupergroupFullInfo>,
    },
    /// Who the user can write as.
    Senders {
        chat_id: i64,
        senders: Vec<ChatMessageSender>,
    },
}

#[relm4::component(pub)]
impl Component for Composer {
    /// The picker beside the chat reads the ways too.
    type Init = (SharedStore, SharedWays);
    type Input = ComposerMsg;
    type Output = ComposerOutput;
    type CommandOutput = ComposerCmd;

    view! {
        // The composer spans the chat pane, not the 800 px message column.
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,

            gtk::Box {
                set_orientation: gtk::Orientation::Vertical,

                gtk::Box {
                    add_css_class: "composer-target",
                    set_spacing: 12,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    set_margin_top: 8,
                    #[watch]
                    set_visible: model.state.target().is_some(),

                    gtk::Image {
                        add_css_class: "accent",
                        #[watch]
                        set_icon_name: Some(compose_icon(&model.state)),
                    },

                    #[name = "target_button"]
                    gtk::Button {
                        add_css_class: "flat",
                        add_css_class: "composer-target-options",
                        set_hexpand: true,
                        // An edited message has no options.
                        #[watch]
                        set_can_target: !model.state.is_editing(),
                        #[watch]
                        set_focusable: !model.state.is_editing(),
                        #[watch]
                        set_tooltip_text: Some(&target_options(&model.state)),

                        gtk::Box {
                            set_spacing: 12,

                            #[local_ref]
                            thumbnail -> gtk::Overlay {},

                            gtk::Box {
                                add_css_class: "composer-target-text",
                                set_orientation: gtk::Orientation::Vertical,
                                set_hexpand: true,

                                gtk::Label {
                                    add_css_class: "caption-heading",
                                    add_css_class: "accent",
                                    set_xalign: 0.0,
                                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    #[watch]
                                    set_label: model.state.target().map_or("", |t| t.title.as_str()),
                                },

                                #[local_ref]
                                target_text -> gtk::Overlay {},
                            },
                        },
                    },

                    gtk::ToggleButton {
                        set_icon_name: "ggram-text-above-symbolic",
                        set_tooltip_text: Some(&gettext("Text Above Media")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Text Above Media"))],
                        set_valign: gtk::Align::Center,
                        add_css_class: "flat",
                        #[watch]
                        set_visible: model.state.is_text_above().is_some(),
                        #[watch]
                        #[block_signal(text_place_toggled)]
                        set_active: model.state.is_text_above().unwrap_or_default(),
                        connect_toggled => ComposerMsg::ToggleTextPlace @text_place_toggled,
                    },

                    gtk::Button {
                        set_icon_name: "ggram-close-symbolic",
                        set_tooltip_text: Some(&gettext("Cancel")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Cancel"))],
                        set_valign: gtk::Align::Center,
                        add_css_class: "flat",
                        connect_clicked => ComposerMsg::Cancel,
                    },
                },

                gtk::Box {
                    add_css_class: "composer-target",
                    set_spacing: 12,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    set_margin_top: 8,
                    #[watch]
                    set_visible: model.link.card.is_some() && !model.has_recording(),

                    gtk::Image {
                        add_css_class: "accent",
                        set_icon_name: Some("ggram-globe-symbolic"),
                    },

                    #[name = "link_button"]
                    gtk::Button {
                        add_css_class: "flat",
                        add_css_class: "composer-target-options",
                        set_hexpand: true,
                        set_tooltip_text: Some(&gettext("Link Preview Options")),

                        gtk::Box {
                            set_spacing: 12,

                            #[local_ref]
                            link_thumbnail -> gtk::Overlay {},

                            gtk::Box {
                                add_css_class: "composer-target-text",
                                set_orientation: gtk::Orientation::Vertical,
                                set_hexpand: true,

                                gtk::Label {
                                    add_css_class: "caption-heading",
                                    add_css_class: "accent",
                                    set_xalign: 0.0,
                                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    #[watch]
                                    set_label: model.link.card.as_ref().map_or("", LinkCard::site),
                                },

                                gtk::Label {
                                    add_css_class: "caption",
                                    add_css_class: "dim-label",
                                    set_xalign: 0.0,
                                    set_ellipsize: gtk::pango::EllipsizeMode::End,
                                    set_single_line_mode: true,
                                    #[watch]
                                    set_label: model.link.card.as_ref().map_or("", LinkCard::summary),
                                },
                            },
                        },
                    },

                    gtk::Button {
                        set_icon_name: "ggram-close-symbolic",
                        set_tooltip_text: Some(&gettext("Remove Link Preview")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Remove Link Preview"))],
                        set_valign: gtk::Align::Center,
                        add_css_class: "flat",
                        connect_clicked => ComposerMsg::DropLinkPreview,
                    },
                },

                gtk::Button {
                    #[watch]
                    set_label: &if model.can_join() == Some(true) { gettext("Join Channel") } else { gettext("Join Group") },
                    #[watch]
                    set_visible: model.can_join().is_some(),
                    add_css_class: "suggested-action",
                    add_css_class: "pill",
                    set_halign: gtk::Align::Center,
                    set_margin_top: 8,
                    set_margin_bottom: 16,
                    connect_clicked => ComposerMsg::Join,
                },

                gtk::Button {
                    #[watch]
                    set_label: &model.gate().map(Gate::label).unwrap_or_default(),
                    #[watch]
                    set_visible: model.gate().is_some(),
                    add_css_class: "suggested-action",
                    add_css_class: "pill",
                    set_halign: gtk::Align::Center,
                    set_margin_top: 8,
                    set_margin_bottom: 16,
                    connect_clicked => ComposerMsg::PassGate,
                },

                // A channel the user only reads: mute, and direct messages where it has them.
                gtk::Box {
                    add_css_class: "composer",
                    set_spacing: 8,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    set_margin_top: 8,
                    set_margin_bottom: 16,
                    #[watch]
                    set_visible: model.can_join().is_none()
                        && model.is_read_only()
                        && !model.has_hidden_author(),

                    gtk::Button {
                        set_tooltip_text: Some(&gettext("Message Channel")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Message Channel"))],
                        add_css_class: "flat",
                        add_css_class: "composer-button",
                        #[watch]
                        set_visible: model.has_direct_messages(),
                        connect_clicked => ComposerMsg::DirectMessages,

                        gtk::Image {
                            set_icon_name: Some("ggram-chats-symbolic"),
                            set_pixel_size: 20,
                        },
                    },

                    gtk::Label {
                        add_css_class: "dim-label",
                        set_hexpand: true,
                        set_label: &gettext("This topic is closed"),
                        #[watch]
                        set_visible: model.is_topic_closed(),
                    },

                    gtk::Button {
                        #[watch]
                        set_visible: model.saved_from_chat().is_some(),
                        add_css_class: "flat",
                        add_css_class: "channel-mute",
                        set_hexpand: true,
                        set_label: &gettext("Open Chat"),
                        connect_clicked => ComposerMsg::OpenSource,
                    },

                    gtk::Button {
                        #[watch]
                        set_visible: !model.is_topic_closed() && model.saved_from_chat().is_none(),
                        add_css_class: "flat",
                        add_css_class: "channel-mute",
                        set_hexpand: true,
                        connect_clicked => ComposerMsg::ToggleMute,

                        adw::ButtonContent {
                            #[watch]
                            set_icon_name: channel::mute_icon(model.is_muted()),
                            #[watch]
                            set_label: &channel::mute_label(model.is_muted()),
                        },
                    },
                },

                // Unigram's composer: one 48 px bar with the buttons inside, bottom-aligned
                // so they stay level with the last line while the text grows.
                gtk::Box {
                    add_css_class: "composer",
                    set_spacing: 8,
                    set_margin_start: 16,
                    set_margin_end: 16,
                    set_margin_top: 8,
                    set_margin_bottom: 16,
                    #[watch]
                    set_visible: model.takes_messages(),
                    add_controller = gtk::EventControllerKey {
                        connect_key_pressed[sender, is_recording = model.is_recording.clone()] => move |_, key, _, _| {
                            if key == gdk::Key::Escape && is_recording.get() {
                                sender.input(ComposerMsg::CancelRecording);
                                return glib::Propagation::Stop;
                            }
                            glib::Propagation::Proceed
                        },
                    },

                    #[local_ref]
                    send_as_button -> gtk::Button {
                        #[watch]
                        set_visible: model.has_sender_choice(),
                    },

                    #[name = "attach_button"]
                    gtk::Button {
                        set_tooltip_text: Some(&gettext("Attach")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Attach"))],
                        set_valign: gtk::Align::End,
                        add_css_class: "flat",
                        add_css_class: "composer-button",
                        #[watch]
                        set_visible: !model.has_recording(),
                        connect_clicked => ComposerMsg::AttachMenu,

                        gtk::Image {
                            set_icon_name: Some("ggram-attach-symbolic"),
                            set_pixel_size: 20,
                        },
                    },

                    gtk::Button {
                        set_tooltip_text: Some(&gettext("Bot Commands")),
                        update_property: &[gtk::accessible::Property::Label(&gettext("Bot Commands"))],
                        set_valign: gtk::Align::End,
                        add_css_class: "flat",
                        add_css_class: "composer-button",
                        #[watch]
                        set_visible: !model.has_recording() && model.has_command_menu(),
                        // Not on a click, which would take the focus from the text first.
                        set_focus_on_click: false,
                        connect_clicked => ComposerMsg::ShowCommands,

                        gtk::Image {
                            set_icon_name: Some("ggram-commands-symbolic"),
                            set_pixel_size: 20,
                        },
                    },

                    // The pill: a Box paints its background, an Overlay or ScrolledWindow does not.
                    #[name = "field"]
                    gtk::Box {
                        add_css_class: "composer-field",
                        set_hexpand: true,
                        #[watch]
                        set_visible: !model.has_recording(),

                    gtk::Overlay {
                        set_hexpand: true,

                        gtk::ScrolledWindow {
                            // One line is lower than the field, by how much depends on the font.
                            set_valign: gtk::Align::Center,
                            set_propagate_natural_height: true,
                            set_max_content_height: 192,
                            set_hscrollbar_policy: gtk::PolicyType::Never,
                            // No scrollbar minimum height: one line stays exactly 48 px.
                            set_vscrollbar_policy: gtk::PolicyType::External,

                            #[name = "composer_view"]
                            gtk::TextView {
                                set_buffer: Some(&model.text.buffer),
                                set_wrap_mode: gtk::WrapMode::WordChar,
                                set_accepts_tab: false,
                                set_top_margin: 9,
                                set_bottom_margin: 9,
                                set_left_margin: 4,
                                // Room for the buttons inside the field.
                                #[watch]
                                set_right_margin: model.buttons_width(),
                                update_property: &[gtk::accessible::Property::Label(&gettext("Message"))],
                                add_controller = gtk::EventControllerKey {
                                    connect_key_pressed[sender, is_composing = model.is_composing.clone(), buffer = model.text.buffer.clone()] => move |_, key, _, state| {
                                        let is_empty = buffer.char_count() == 0;
                                        composer_key(&sender, &is_composing, is_empty, key, state)
                                    },
                                },
                            },
                        },

                        add_overlay: emoji = &gtk::Button {
                            set_tooltip_text: Some(&gettext("Emoji, Stickers and GIFs")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Emoji, Stickers and GIFs"))],
                            set_halign: gtk::Align::End,
                            set_valign: gtk::Align::End,
                            set_margin_bottom: 4,
                            set_margin_end: 4,
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            #[watch]
                            set_visible: !model.has_recording(),

                            #[wrap(Some)]
                            set_child = &gtk::Image {
                                set_icon_name: Some("ggram-emoji-symbolic"),
                                set_pixel_size: 20,
                            },

                            connect_clicked => ComposerMsg::TogglePicker,
                        },
                        add_overlay = &gtk::ToggleButton {
                            set_tooltip_text: Some(&gettext("Bot Keyboard")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Bot Keyboard"))],
                            set_halign: gtk::Align::End,
                            set_valign: gtk::Align::End,
                            set_margin_bottom: 4,
                            set_margin_end: 40,
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            set_focus_on_click: false,
                            #[watch]
                            set_visible: model.keyboard.is_some(),
                            #[watch]
                            #[block_signal(toggle_keyboard)]
                            set_active: model.shows_keyboard(),
                            connect_toggled => ComposerMsg::ToggleKeyboard @toggle_keyboard,

                            #[wrap(Some)]
                            set_child = &gtk::Image {
                                set_icon_name: Some("ggram-keyboard-symbolic"),
                                set_pixel_size: 20,
                            },
                        },
                        add_overlay = &gtk::Button {
                            set_tooltip_text: Some(&gettext("Scheduled Messages")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Scheduled Messages"))],
                            set_halign: gtk::Align::End,
                            set_valign: gtk::Align::End,
                            set_margin_bottom: 4,
                            #[watch]
                            set_margin_end: if model.keyboard.is_some() { 76 } else { 40 },
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            #[watch]
                            set_visible: model.has_schedule_button(),
                            connect_clicked => ComposerMsg::ShowSchedule,

                            #[wrap(Some)]
                            set_child = &gtk::Image {
                                set_icon_name: Some("ggram-calendar-symbolic"),
                                set_pixel_size: 20,
                            },
                        },
                        add_overlay: effect_button = &gtk::Button {
                            set_halign: gtk::Align::End,
                            set_valign: gtk::Align::End,
                            set_margin_bottom: 4,
                            #[watch]
                            set_margin_end: 4 + 36 * (model.fixed_buttons() - 1),
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            set_focus_on_click: false,
                            #[watch]
                            set_visible: model.shown_effect().is_some(),
                            #[watch]
                            set_label: &model.shown_effect().map(|effect| as_picture(&effect.emoji)).unwrap_or_default(),
                            set_tooltip_text: Some(&gettext("Message Effect")),
                            connect_clicked => ComposerMsg::EffectMenu,
                        },
                        add_overlay: timer_button = &gtk::Button {
                            set_halign: gtk::Align::End,
                            set_valign: gtk::Align::End,
                            set_margin_bottom: 4,
                            #[watch]
                            set_margin_end: 4 + 36 * model.fixed_buttons(),
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            set_focus_on_click: false,
                            #[watch]
                            set_visible: model.auto_delete_time().is_some(),
                            #[watch]
                            set_sensitive: model.can_change_auto_delete(),
                            #[watch]
                            set_tooltip_text: Some(&model.auto_delete_hint()),
                            #[watch]
                            update_property: &[gtk::accessible::Property::Label(&model.auto_delete_hint())],
                            connect_clicked => ComposerMsg::AutoDeleteMenu,

                            #[wrap(Some)]
                            set_child = &gtk::Label {
                                #[watch]
                                set_label: &model.auto_delete_time().map(format_timer_short).unwrap_or_default(),
                                add_css_class: "composer-timer",
                                set_halign: gtk::Align::Center,
                                set_valign: gtk::Align::Center,
                            },
                        },
                        add_overlay: placeholder = &gtk::Label {
                            #[watch]
                            set_label: &model.placeholder(),
                            add_css_class: "dim-label",
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            #[watch]
                            set_margin_end: model.buttons_width(),
                            set_halign: gtk::Align::Start,
                            set_valign: gtk::Align::Center,
                            set_margin_start: 4,
                            set_can_target: false,
                        },
                    },

                    },

                    // Shown in place of the text while recording.
                    gtk::Box {
                        add_css_class: "composer-field",
                        set_spacing: 8,
                        set_hexpand: true,
                        set_valign: gtk::Align::Center,
                        #[watch]
                        set_visible: model.recorder.is_some(),

                        gtk::Box {
                            add_css_class: "recording-dot",
                            set_valign: gtk::Align::Center,
                        },

                        gtk::Label {
                            add_css_class: "numeric",
                            add_css_class: "heading",
                            set_width_chars: 5,
                            #[watch]
                            set_label: &elapsed_label(model.elapsed),
                        },

                        #[name = "levels_area"]
                        gtk::DrawingArea {
                            add_css_class: "recording-levels",
                            set_hexpand: true,
                            set_halign: gtk::Align::Start,
                            set_content_width: LEVEL_BARS as i32 * BAR_STEP,
                            set_content_height: 24,
                        },

                        gtk::Label {
                            set_label: &gettext("Release outside of circle to cancel"),
                            set_ellipsize: gtk::pango::EllipsizeMode::End,
                            add_css_class: "dim-label",
                            set_margin_end: 12,
                            #[watch]
                            set_visible: model.is_held,
                        },

                        gtk::Button {
                            set_label: &gettext("Cancel"),
                            add_css_class: "flat",
                            #[watch]
                            set_visible: !model.is_held,
                            connect_clicked => ComposerMsg::CancelRecording,
                        },

                        gtk::Button {
                            set_icon_name: "ggram-pause-symbolic",
                            set_tooltip_text: Some(&gettext("Pause Recording")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Pause Recording"))],
                            set_valign: gtk::Align::Center,
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            #[watch]
                            set_visible: !model.is_held,
                            connect_clicked => ComposerMsg::PauseRecording,
                        },
                    },

                    gtk::Box {
                        add_css_class: "composer-field",
                        set_spacing: 4,
                        set_hexpand: true,
                        set_valign: gtk::Align::Center,
                        #[watch]
                        set_visible: model.review.is_open(),

                        gtk::Button {
                            set_icon_name: "ggram-delete-symbolic",
                            set_tooltip_text: Some(&gettext("Delete Recording")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Delete Recording"))],
                            set_valign: gtk::Align::Center,
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            connect_clicked => ComposerMsg::CancelRecording,
                        },

                        #[local_ref]
                        review_root -> gtk::Box {},

                        gtk::Button {
                            #[watch]
                            set_icon_name: if model.records_video { ButtonMode::Video } else { ButtonMode::Voice }.icon(),
                            set_tooltip_text: Some(&gettext("Continue Recording")),
                            update_property: &[gtk::accessible::Property::Label(&gettext("Continue Recording"))],
                            set_valign: gtk::Align::Center,
                            add_css_class: "flat",
                            add_css_class: "composer-button",
                            connect_clicked => ComposerMsg::ResumeRecording,
                        },
                    },

                    // Keeps the place while the parts are put together.
                    adw::Spinner {
                        set_hexpand: true,
                        #[watch]
                        set_visible: model.is_joining,
                    },


                    #[name = "send_button"]
                    gtk::Button {
                        #[watch]
                        set_tooltip_text: Some(&model.button.tooltip()),
                        set_valign: gtk::Align::End,
                        add_css_class: "flat",
                        add_css_class: "composer-button",
                        add_css_class: "send-button",
                        #[watch]
                        set_class_active: ("recording", model.recorder.is_some()),
                        connect_clicked => ComposerMsg::SendButton,

                        gtk::Box {
                            set_halign: gtk::Align::Center,

                            gtk::Image {
                                #[watch]
                                set_icon_name: Some(model.button.icon()),
                                set_pixel_size: 20,
                                #[watch]
                                set_visible: model.countdown().is_none(),
                            },

                            gtk::Label {
                                add_css_class: "countdown",
                                #[watch]
                                set_label: &model.countdown().unwrap_or_default(),
                                #[watch]
                                set_visible: model.countdown().is_some(),
                            },
                        },
                    },
                },

                gtk::Revealer {
                    set_transition_type: gtk::RevealerTransitionType::SlideUp,
                    #[watch]
                    set_reveal_child: model.shows_keyboard(),

                    #[local_ref]
                    keyboard_root -> gtk::ScrolledWindow {
                        set_margin_start: 16,
                        set_margin_end: 16,
                        set_margin_bottom: 16,
                    },
                },
            },
        }
    }

    fn init(
        (store, pick_ways): (SharedStore, SharedWays),
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let circle = VideoCircle::new();
        let target_label = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let (input, output) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        let effects = Offer::new(move |effect| {
            input.emit(ComposerMsg::EffectPicked);
            if let Some(effect) = effect {
                output.emit(ComposerOutput::PreviewEffect(effect.id));
            }
        });
        let mut model = Composer {
            store,
            chat_id: None,
            slow_mode: SlowMode::default(),
            send_as: SendAs::new(&sender),
            open_chat: Rc::default(),
            picker: None,
            can_dock: true,
            can_write: true,
            thread: None,
            is_schedule: false,
            delivery: Delivery::Now,
            ways: Rc::default(),
            pick_ways,
            effects,
            text: RichText::new(),
            state: ComposerState::Idle,
            thumbnail: Thumbnail::new(),
            target_emoji: EmojiLabel::new(&target_label, PREVIEW_SIDE),
            target_label,
            is_composing: Rc::new(Cell::new(false)),
            draft: None,
            link: link::Draft::default(),
            link_thumbnail: Thumbnail::new(),
            typing: Typing::default(),
            button: ButtonMode::Voice,
            records_video: preferences::load().records_video,
            recorder: None,
            pauses: false,
            so_far: None,
            film_thumbnail: None,
            is_joining: false,
            review: Review::new(circle.clone()),
            is_held: false,
            can_hold: Rc::default(),
            circle,
            lock_hint: hold::lock_hint(),
            is_recording: Rc::new(Cell::new(false)),
            levels: Rc::default(),
            elapsed: Duration::ZERO,
            start_parameter: None,
            markup_id: 0,
            keyboard: None,
            keyboard_view: KeyboardView::new(),
            closed_keyboards: HashSet::new(),
            asked_reply: None,
            commands: None,
            suggestions: None,
            inline: InlineBots::default(),
            kept_emoticon: None,
            word_generation: 0,
        };
        let keyboard_root = &model.keyboard_view.root;
        let review_root = &model.review.root;
        let send_as_button = &model.send_as.button;
        let thumbnail = &model.thumbnail.root;
        let link_thumbnail = &model.link_thumbnail.root;
        set_resting(&model.target_emoji.root, true);
        let target_text = &model.target_emoji.root;
        let widgets = view_output!();
        add_menu_actions(&root, &sender);
        let input = sender.clone();
        connect_options(&widgets.target_button, move |x, y| {
            input.input(ComposerMsg::TargetMenu(x, y));
        });
        let input = sender.clone();
        connect_options(&widgets.link_button, move |x, y| {
            input.input(ComposerMsg::LinkMenu(x, y));
        });
        let (ways, input) = (model.ways.clone(), sender.input_sender().clone());
        send_menu::install(
            &widgets.send_button,
            model.effects.clone(),
            move || ways.get(),
            move |delivery| input.emit(ComposerMsg::Deliver(delivery, Box::new(ComposerMsg::Send))),
        );
        let (can_hold, input) = (model.can_hold.clone(), sender.input_sender().clone());
        hold::install(
            &widgets.send_button,
            move || can_hold.get(),
            move |hold| input.emit(ComposerMsg::Hold(hold)),
        );
        let input = sender.input_sender().clone();
        model.suggestions = Some(Suggestions::new(
            &widgets.field,
            &widgets.composer_view,
            move |picked, how| input.emit(ComposerMsg::Accept(picked, how)),
        ));
        let input = sender.input_sender().clone();
        model
            .inline
            .install(&widgets.field, &widgets.composer_view, input);
        format::install(&widgets.composer_view, &model.text);
        paste::install_formatted(&widgets.composer_view, &model.text);
        paste::install(&widgets.composer_view, &sender);
        keep_cursor::install(&widgets.composer_view);
        emoji_pictures::install(&widgets.composer_view, &model.text);

        let levels = model.levels.clone();
        widgets
            .levels_area
            .set_draw_func(move |area, cr, width, height| {
                let levels: Vec<u8> = levels.borrow().iter().copied().collect();
                draw_waveform(area, cr, width, height, &levels);
            });

        let placeholder = widgets.placeholder.clone();
        let is_programmatic = model.text.is_programmatic.clone();
        let typing_sender = sender.clone();
        model.text.buffer.connect_changed(move |buffer| {
            placeholder.set_visible(buffer.char_count() == 0);
            if !is_programmatic.get() {
                typing_sender.input(ComposerMsg::TextChanged);
            }
        });

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: ComposerMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        // Fires for every keystroke: only the switch between microphone and Send re-renders.
        if let ComposerMsg::TextChanged = msg {
            emoticons::replace_typed(&self.text, &mut self.kept_emoticon);
            self.notify_typing();
            let had_link = self.link.card.is_some();
            self.check_link(&sender);
            self.check_word(&sender);
            if !had_link && self.button == self.button_mode() {
                return;
            }
        }

        let opens = matches!(
            msg,
            ComposerMsg::Open(_) | ComposerMsg::OpenThread(_) | ComposerMsg::OpenSchedule(_)
        );
        let mut opens_schedule = false;
        let msg = match msg {
            ComposerMsg::Deliver(delivery, msg) => {
                opens_schedule = matches!(delivery, Delivery::Later(_)) && !self.is_schedule;
                self.delivery = delivery;
                *msg
            }
            msg if self.needs_time(&msg) => {
                self.ask_time(msg, root, &sender);
                self.update_view(widgets, sender);
                return;
            }
            msg => msg,
        };
        if !matches!(self.delivery, Delivery::Later(_)) && self.is_too_early(&msg, &sender) {
            self.delivery = Delivery::Now;
            self.update_view(widgets, sender);
            return;
        }

        match msg {
            ComposerMsg::Deliver(..) => {}
            ComposerMsg::SlowMode { chat_id, info } => {
                self.slow_mode_changed(chat_id, &info, &sender);
            }
            ComposerMsg::MessageSent => self.message_sent(&sender),
            ComposerMsg::CountDown => self.count_on(&sender),
            ComposerMsg::ShowSchedule => {
                let _ = sender.output(ComposerOutput::OpenSchedule);
            }
            ComposerMsg::EffectMenu => {
                send_menu::show_effects(widgets.effect_button.upcast_ref(), &self.effects);
            }
            // The mark in the message box follows with the view.
            ComposerMsg::EffectPicked => {}
            ComposerMsg::AutoDeleteMenu => self.show_auto_delete(&widgets.timer_button, &sender),
            ComposerMsg::OpenSchedule(chat_id) => {
                self.is_schedule = true;
                self.open(chat_id, &sender);
            }
            ComposerMsg::SendTake(take) => self.send_take(&take, &sender),
            ComposerMsg::Hold(hold) => self.hold(hold, &sender),
            ComposerMsg::TogglePicker if self.can_dock => {
                let _ = sender.output(ComposerOutput::TogglePicker);
            }
            ComposerMsg::TogglePicker => self.open_picker(&widgets.emoji, &sender),
            ComposerMsg::SetDocking(can_dock) => self.can_dock = can_dock,
            ComposerMsg::Pick(Pick::Toast(text)) => {
                let _ = sender.output(ComposerOutput::Toast(text));
            }
            ComposerMsg::Pick(Pick::Silent(content)) => {
                let send = ComposerMsg::Pick(Pick::Message(content));
                sender.input(ComposerMsg::Deliver(Delivery::Silent, Box::new(send)));
            }
            ComposerMsg::Pick(Pick::Later(content)) => {
                self.ask_time(ComposerMsg::Pick(Pick::Message(content)), root, &sender);
            }
            ComposerMsg::Pick(Pick::Caption(gif)) => self.write_gif_caption(*gif, root, &sender),
            ComposerMsg::Pick(pick) => {
                match pick {
                    Pick::Emoji(text) => self.text.buffer.insert_at_cursor(&text),
                    Pick::CustomEmoji(text, id) => self.text.insert_custom_emoji(text, id),
                    Pick::Message(content) => self.send_content(*content, &sender),
                    Pick::Silent(_) | Pick::Later(_) | Pick::Caption(_) | Pick::Toast(_) => {}
                }
                if self.can_dock {
                    widgets.composer_view.grab_focus();
                }
            }
            ComposerMsg::Open(chat_id) => self.open(chat_id, &sender),
            ComposerMsg::OpenThread(thread) => {
                let chat_id = thread.chat_id;
                self.thread = Some(thread);
                self.open(chat_id, &sender);
            }
            ComposerMsg::ThreadChanged(thread) => self.thread = Some(thread),
            ComposerMsg::Close => self.close(),
            ComposerMsg::ChatChanged => self.refresh_sender(&sender),
            ComposerMsg::TextChanged => {}
            ComposerMsg::SendAsMenu => self.show_senders(&sender),
            ComposerMsg::SendAs {
                sender: picked,
                is_locked,
            } => self.choose_sender(picked, is_locked, &sender),
            ComposerMsg::PreviewLink(generation) => self.preview_link(generation, &sender),
            ComposerMsg::LinkMenu(x, y) => self.show_link_menu(&widgets.link_button, x, y),
            ComposerMsg::ToggleLinkPlace => self.link.toggle_place(),
            ComposerMsg::ToggleLinkSize => self.link.toggle_size(),
            ComposerMsg::ChooseLink(address) => {
                self.link.choose(address);
                self.preview_link(self.link.generation, &sender);
            }
            ComposerMsg::DropLinkPreview => {
                self.link.drop_card();
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::FlushDraft => self.flush_draft(&sender),
            ComposerMsg::Reply(target) => {
                self.set_state(Event::Reply(compose_target(*target)));
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::Edit(target) if target.rich.is_some() => self.edit_article(root, &target),
            ComposerMsg::Edit(target) => {
                self.start_edit(*target);
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::Forward(forward) => {
                self.set_forward(*forward);
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::AskBot(generation) => self.ask_bot(generation, root, &sender),
            ComposerMsg::MayLocate(is_allowed) => self.may_locate(is_allowed, root, &sender),
            ComposerMsg::Located(location) => self.located(location, &sender),
            ComposerMsg::Inline(event) => self.on_inline(event, &sender),
            ComposerMsg::Write(text) => self.write(&text, &sender),
            ComposerMsg::ToggleTextPlace => {
                self.state.toggle_text_place();
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::TargetMenu(x, y) => self.show_target_menu(&widgets.target_button, x, y),
            ComposerMsg::ShowReplied => {
                if let Some(target) = self.state.target() {
                    let _ = sender.output(ComposerOutput::ShowMessage {
                        chat_id: target.from_chat_id,
                        message_id: target.message_id,
                    });
                }
            }
            ComposerMsg::ReplyElsewhere => self.ask_reply_elsewhere(&sender),
            ComposerMsg::TakeReply(target) => {
                self.set_state(Event::Reply(*target));
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::ToggleForwardSender => self.change_forward(Forward::toggle_sender),
            ComposerMsg::ToggleForwardCaption => self.change_forward(Forward::toggle_caption),
            ComposerMsg::ForwardElsewhere => self.forward_elsewhere(root, &sender),
            ComposerMsg::Step(step) => {
                let is_free = self.state == ComposerState::Idle && self.text.is_empty();
                let edits = step == Step::LineUp && is_free && !self.has_recording();
                let _ = sender.output(if edits {
                    ComposerOutput::EditLast
                } else {
                    ComposerOutput::Step(step)
                });
            }
            ComposerMsg::Type(typed) => {
                if widgets.composer_view.is_mapped() && !self.has_recording() {
                    widgets.composer_view.grab_focus();
                    self.text.buffer.insert_at_cursor(&typed.to_string());
                }
            }
            ComposerMsg::Paste => {
                if widgets.composer_view.is_mapped() && !self.has_recording() {
                    widgets.composer_view.grab_focus();
                    widgets.composer_view.emit_paste_clipboard();
                }
            }
            ComposerMsg::StepReply { is_older } => {
                let from = match &self.state {
                    ComposerState::Idle => None,
                    ComposerState::Reply(target) if target.from_chat_id.is_none() => {
                        Some(target.message_id)
                    }
                    _ => return,
                };
                let _ = sender.output(ComposerOutput::StepReply { from, is_older });
            }
            ComposerMsg::Record => {
                let is_free = !self.has_recording() && !self.state.sends_alone();
                if is_free && self.can_write && self.takes_messages() {
                    self.start_recording(&sender);
                }
            }
            ComposerMsg::Focus => {
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::Send => self.send(&sender),
            ComposerMsg::Cancel => self.cancel(),
            ComposerMsg::AttachMenu => self.show_attach_menu(&widgets.attach_button),
            ComposerMsg::Camera => {
                let sender = sender.clone();
                camera_dialog::present(root, move |path| {
                    sender.input(ComposerMsg::Preview(vec![path]));
                });
            }
            ComposerMsg::Poll => {
                let sender = sender.clone();
                poll_dialog::present(root, self.is_channel(), move |poll| {
                    sender.input(ComposerMsg::SendContent(Box::new(poll)));
                });
            }
            ComposerMsg::Location => {
                let input = sender.input_sender().clone();
                location::picker::present(root, move |location| {
                    let content = InputMessageContent::InputMessageLocation(InputMessageLocation {
                        location,
                    });
                    input.emit(ComposerMsg::SendContent(Box::new(content)));
                });
            }
            ComposerMsg::Contact => {
                let sender = sender.clone();
                attach::pick_contact(root, &self.store, move |contact| {
                    sender.input(ComposerMsg::SendContent(Box::new(contact)));
                });
            }
            ComposerMsg::ArticleSent(chat_id) => {
                if self.chat_id == Some(chat_id) && self.state.reply_to().is_some() {
                    self.set_state(Event::Sent);
                }
            }
            ComposerMsg::Article => self.write_article(root, &sender),
            ComposerMsg::SendContent(content) => self.send_content(*content, &sender),
            ComposerMsg::PickFiles => {
                let sender = sender.clone();
                attach::pick_files(root, move |paths| sender.input(ComposerMsg::Preview(paths)));
            }
            ComposerMsg::Preview(_) if !self.can_write => {
                let error = gettext("Nothing can be sent here");
                let _ = sender.output(ComposerOutput::Toast(error));
            }
            ComposerMsg::Preview(paths) if self.state.is_editing() => {
                self.replace_file(paths, &sender);
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::Preview(paths) => {
                let sender = sender.clone();
                let ways = self.file_ways();
                let caption = self.caption().unwrap_or_default();
                attach_preview::present(
                    root,
                    paths,
                    &caption,
                    ways,
                    &self.effects,
                    move |attachments, delivery| {
                        let send = ComposerMsg::SendFiles(attachments);
                        sender.input(match delivery {
                            Delivery::Now => send,
                            delivery => ComposerMsg::Deliver(delivery, Box::new(send)),
                        });
                    },
                );
            }
            ComposerMsg::SendFiles(attachments) => self.send_files(attachments, &sender),
            ComposerMsg::SendButton => {
                if self.is_at_pause() && self.recorder.is_some() {
                    self.drop_recorder();
                    self.review_so_far();
                    self.send_reviewed(&sender);
                } else if self.recorder.is_some() {
                    self.stop_recording(&sender);
                } else if self.has_recording() {
                    self.send_reviewed(&sender);
                } else if self.is_mic() {
                    self.records_video = !self.records_video;
                    let records_video = self.records_video;
                    preferences::update(|stored| stored.records_video = records_video);
                } else {
                    self.send(&sender);
                }
            }
            ComposerMsg::CancelRecording => self.discard_recording(),
            ComposerMsg::PauseRecording => {
                if self.is_at_pause() {
                    self.drop_recorder();
                    self.review_so_far();
                } else {
                    self.pauses = true;
                    self.stop_recording(&sender);
                }
            }
            ComposerMsg::ResumeRecording => self.resume_recording(&sender),
            ComposerMsg::ToggleMute => self.toggle_mute(),
            ComposerMsg::OpenSource => {
                if let Some(chat_id) = self.saved_from_chat() {
                    let _ = sender.output(ComposerOutput::OpenChat(chat_id));
                }
            }
            ComposerMsg::DirectMessages => self.open_direct_messages(&sender),
            ComposerMsg::Recorded(event) => self.recorded(event, &sender),
            ComposerMsg::Join => self.join(&sender),
            ComposerMsg::PassGate => self.pass_gate(&sender),
            ComposerMsg::OfferStart {
                parameter,
                is_automatic,
            } => {
                self.start_parameter = Some(parameter);
                if is_automatic {
                    self.pass_gate(&sender);
                }
            }
            ComposerMsg::ToggleKeyboard => {
                if let Some(id) = self.keyboard.as_ref().map(|keyboard| keyboard.message_id)
                    && !self.closed_keyboards.remove(&id)
                {
                    self.closed_keyboards.insert(id);
                }
            }
            ComposerMsg::PressKey(button) => self.press_key(*button, root, &sender),
            ComposerMsg::SharePhoneNumber => self.share_phone_number(&sender),
            ComposerMsg::ShowCommands => {
                widgets.composer_view.grab_focus();
                self.toggle_commands();
            }
            ComposerMsg::SendCommand(command) => self.send_command(command, &sender),
            ComposerMsg::FindWord(generation) => self.find_word(generation, &sender),
            ComposerMsg::Mention(id) => {
                self.mention(id);
                widgets.composer_view.grab_focus();
            }
            ComposerMsg::Accept(picked, how) => {
                self.accept(picked, how, &sender);
                widgets.composer_view.grab_focus();
            }
        }

        self.delivery = Delivery::Now;
        if opens_schedule {
            let _ = sender.output(ComposerOutput::OpenSchedule);
        }
        self.check_link(&sender);
        self.button = self.button_mode();
        self.can_hold.set(self.is_mic());
        self.lock_hint.set_visible(self.is_held);
        // Escape cancels a recording only from inside the message box.
        let is_recording = self.has_recording();
        if is_recording && !self.is_recording.get() {
            widgets.send_button.grab_focus();
        } else if self.is_recording.get() && !is_recording {
            widgets.composer_view.grab_focus();
        }
        self.ways.set(self.ways());
        self.pick_ways.set(self.file_ways());
        self.effects
            .set(self.available_effects(), self.store.borrow().is_premium());
        self.is_recording.set(is_recording);
        self.check_markup(&sender);
        let can_write = self.takes_messages();
        if self.chat_id.is_some() && self.can_write != can_write {
            self.can_write = can_write;
            let _ = sender.output(ComposerOutput::CanWrite(can_write));
        }
        self.update_view(widgets, sender);
        if opens {
            // Not before: between two chats it is hidden.
            widgets.composer_view.grab_focus();
        }
        widgets.levels_area.queue_draw();
        widgets
            .send_button
            .update_property(&[gtk::accessible::Property::Label(&self.button.label())]);
    }

    fn update_cmd(&mut self, cmd: ComposerCmd, sender: ComponentSender<Self>, root: &Self::Root) {
        match cmd {
            ComposerCmd::PickReplyChat {
                from_chat_id,
                target,
            } => self.pick_reply_chat(from_chat_id, *target, root, &sender),
            ComposerCmd::DraftReply {
                chat_id,
                reply_to,
                replied,
            } => {
                if self.chat_id == Some(chat_id) {
                    self.set_draft_reply(&reply_to, replied.as_deref());
                }
            }
            ComposerCmd::EditDone {
                chat_id,
                message_id,
                error,
            } => {
                if let Some(error) = error {
                    let _ = sender.output(ComposerOutput::Toast(error));
                }
                if let Some(message_id) = message_id {
                    let _ = sender.output(ComposerOutput::MediaEditChanged {
                        chat_id,
                        message_id,
                    });
                }
            }
            ComposerCmd::Failed(error) => {
                let _ = sender.output(ComposerOutput::Toast(error));
            }
            ComposerCmd::SlowMode { chat_id, info } => {
                self.slow_mode_changed(chat_id, &info, &sender);
            }
            ComposerCmd::Senders { chat_id, senders } => self.senders_found(chat_id, senders),
            ComposerCmd::OpenChat(chat_id) => {
                let _ = sender.output(ComposerOutput::OpenChat(chat_id));
            }
            ComposerCmd::DraftSaved => {
                let _ = sender.output(ComposerOutput::DraftSaved);
            }
            ComposerCmd::LinkPreview { generation, card } => {
                if self.link.generation == generation {
                    self.link_thumbnail
                        .show(card.as_ref().and_then(|card| card.thumbnail()).as_ref());
                    self.link.card = card.map(|card| *card);
                }
            }
            ComposerCmd::Markup {
                chat_id,
                message_id,
                request,
            } => {
                if self.chat_id == Some(chat_id) && self.markup_id == message_id {
                    self.show_request(request, &sender);
                }
            }
            ComposerCmd::Commands { chat_id, commands } => {
                if self.chat_id == Some(chat_id) {
                    self.commands = Some(commands);
                    self.check_word(&sender);
                }
            }
            ComposerCmd::People {
                generation,
                query,
                bots,
                members,
            } => {
                if self.word_generation == generation {
                    let own_id = self.store.borrow().my_user().map(|me| me.id);
                    self.suggest(&suggestions::people(&bots, &members, &query, own_id));
                }
            }
            ComposerCmd::Joined(joined) => self.joined(joined, &sender),
            ComposerCmd::Answered(answer) => self.show_answer(*answer, root, &sender),
            ComposerCmd::Suggested { generation, found } => {
                if self.word_generation == generation {
                    self.suggest(&found);
                }
            }
            ComposerCmd::Done => {}
        }
    }
}

impl Composer {
    fn can_join(&self) -> Option<bool> {
        let store = self.store.borrow();
        let has_comments = self.thread.as_ref().is_some_and(|it| !it.is_topic());
        if has_comments && !self.chat_id.is_some_and(|id| store.must_join(id)) {
            return None;
        }
        join::can_join(&store, self.chat_id)
    }

    /// What the open chat allows for files; the scheduled ones ask for the time by themselves.
    fn file_ways(&self) -> Option<Ways> {
        if self.is_schedule {
            return None;
        }
        let is_reminder = self.chat_is(|store, chat| store.is_saved_messages(chat));
        Some(Ways {
            is_silent: !is_reminder,
            is_later: self.thread.as_ref().is_none_or(|thread| thread.is_topic()),
            is_when_online: self.chat_is(Store::knows_online),
            is_reminder,
        })
    }

    fn ways(&self) -> Option<Ways> {
        let has_message = !self.has_recording() && !self.is_mic() && !self.state.is_editing();
        self.file_ways().filter(|_| has_message)
    }

    /// Among the scheduled messages nothing goes out without a time.
    fn needs_time(&self, msg: &ComposerMsg) -> bool {
        self.is_schedule
            && match msg {
                ComposerMsg::Send | ComposerMsg::SendButton => {
                    !self.has_recording() && !self.is_mic() && !self.state.is_editing()
                }
                ComposerMsg::Pick(Pick::Message(_))
                | ComposerMsg::SendContent(_)
                | ComposerMsg::SendFiles(_)
                | ComposerMsg::Inline(inline_results::Event::Pick(_))
                | ComposerMsg::SendTake(_) => true,
                _ => false,
            }
    }

    fn ask_time(
        &self,
        msg: ComposerMsg,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        let question = Question {
            purpose: Purpose::of_message(self.chat_is(|store, chat| store.is_saved_messages(chat))),
            can_wait_online: self.chat_is(Store::knows_online),
            current: None,
        };
        let (msg, sender) = (RefCell::new(Some(msg)), sender.clone());
        schedule::present(root, question, move |state| {
            if let Some(msg) = msg.take() {
                sender.input(ComposerMsg::Deliver(Delivery::Later(state), Box::new(msg)));
            }
        });
    }

    fn take_options(&mut self) -> Option<MessageSendOptions> {
        std::mem::take(&mut self.delivery).options()
    }

    fn has_schedule_button(&self) -> bool {
        !self.is_schedule && self.thread.is_none() && self.chat_is(|_, c| c.has_scheduled_messages)
    }

    /// Of those inside the text field.
    fn buttons_width(&self) -> i32 {
        36 * (self.fixed_buttons() + i32::from(self.auto_delete_time().is_some()))
    }

    /// Those that stay while there is text.
    fn fixed_buttons(&self) -> i32 {
        1 + i32::from(self.keyboard.is_some())
            + i32::from(self.has_schedule_button())
            + i32::from(self.shown_effect().is_some())
    }

    /// Edited messages keep what they were sent with.
    fn shown_effect(&self) -> Option<SharedEffect> {
        self.effects.picked().filter(|_| !self.state.is_editing())
    }

    /// Only people take them.
    fn available_effects(&self) -> Option<UpdateAvailableMessageEffects> {
        let is_person = self.thread.is_none()
            && self
                .chat_is(|store, chat| store::is_private(chat) && !store.is_saved_messages(chat));
        is_person.then(|| self.store.borrow().effects.clone())
    }

    /// Of a chat with a timer, while nothing is written.
    fn auto_delete_time(&self) -> Option<i32> {
        if self.is_schedule || self.thread.is_some() || !self.text.is_empty() {
            return None;
        }
        let store = self.store.borrow();
        let time = store.chats.get(&self.chat_id?)?.message_auto_delete_time;
        (time > 0).then_some(time)
    }

    fn can_change_auto_delete(&self) -> bool {
        self.chat_is(auto_delete::can_change)
    }

    fn auto_delete_hint(&self) -> String {
        let time = self.auto_delete_time().map(format_timer);
        gettext("Messages in this chat are automatically deleted {time} after they have been sent")
            .replace("{time}", &time.unwrap_or_default())
    }

    fn show_auto_delete(&self, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(time)) = (self.chat_id, self.auto_delete_time()) else {
            return;
        };
        let output = sender.output_sender().clone();
        auto_delete::popup(button.upcast_ref(), chat_id, time, move |error| {
            output.emit(ComposerOutput::Toast(error));
        });
    }

    fn topic(&self) -> Option<MessageTopic> {
        // Telegram sorts what is written into Saved Messages by itself.
        let thread = self.thread.as_ref();
        thread
            .filter(|thread| thread.saved_from().is_none())
            .map(|thread| thread.topic())
    }

    fn is_saved_elsewhere(&self) -> bool {
        let thread = self.thread.as_ref();
        thread.is_some_and(|thread| thread.saved_from().is_some() && !thread.is_notes())
    }

    fn has_hidden_author(&self) -> bool {
        self.is_saved_elsewhere() && self.saved_from_chat().is_none()
    }

    fn saved_from_chat(&self) -> Option<i64> {
        match self.thread.as_ref()?.saved_from()? {
            SavedMessagesTopicType::SavedFromChat(from) => Some(from.chat_id),
            _ => None,
        }
    }

    fn stored_draft(&self, chat_id: i64) -> Option<DraftMessage> {
        if self.is_schedule {
            return None;
        }
        if let Some(thread) = self.thread.as_ref().filter(|thread| !thread.is_notes()) {
            return thread.draft.clone();
        }
        let store = self.store.borrow();
        store.chats.get(&chat_id)?.draft_message.clone()
    }

    /// Reads the open chat; `false` without one.
    fn chat_is(&self, test: impl Fn(&Store, &Chat) -> bool) -> bool {
        let store = self.store.borrow();
        self.chat_id
            .and_then(|chat_id| store.chats.get(&chat_id))
            .is_some_and(|chat| test(&store, chat))
    }

    /// Admins who can edit but not post still need the composer for an edit.
    fn is_read_only(&self) -> bool {
        !self.state.is_editing()
            && (self.chat_is(Store::is_read_only)
                || self.is_topic_closed()
                || self.is_saved_elsewhere())
    }

    fn forum_topic(&self) -> Option<&ForumTopicInfo> {
        self.thread.as_ref()?.forum_topic()
    }

    /// Those who may open it again still write there.
    fn is_topic_closed(&self) -> bool {
        self.forum_topic()
            .is_some_and(|topic| topic.is_closed && !topic.is_outgoing)
            && !self.chat_is(Store::can_manage_topics)
    }

    fn has_direct_messages(&self) -> bool {
        self.chat_is(Store::has_direct_messages)
    }

    fn is_muted(&self) -> bool {
        self.chat_is(Store::is_muted)
    }

    fn toggle_mute(&self) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        tdlib::fire(chats::set_muted(
            chat.id,
            chat.notification_settings.clone(),
            !store.is_muted(chat),
        ));
    }

    fn open_direct_messages(&self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let channel = chat.r#type.clone();
        sender.oneshot_command(async move {
            match channel::direct_messages_chat(channel).await {
                Ok(Some(chat_id)) => ComposerCmd::OpenChat(chat_id),
                Ok(None) => ComposerCmd::Failed(gettext("This channel has no direct messages")),
                Err(error) => ComposerCmd::Failed(error.message),
            }
        });
    }

    fn set_state(&mut self, event: Event) {
        self.state = std::mem::take(&mut self.state).next(event);
        self.is_composing.set(self.state != ComposerState::Idle);
        self.finish_asked_reply();
        self.show_target();
    }

    fn show_target(&self) {
        let target = self.state.target();
        self.target_label
            .set_markup(target.map_or("", |target| target.markup.as_str()));
        self.target_emoji.bind(
            target
                .map(|target| target.places.clone())
                .unwrap_or_default(),
        );
        let edit = target.and_then(|target| target.edit.as_ref());
        match edit.and_then(|edit| edit.new_file.as_ref()) {
            Some(path) if attach::is_photo(path) => self.thumbnail.show_path(path),
            Some(_) => self.thumbnail.show(None),
            None => self
                .thumbnail
                .show_preview(target.and_then(|target| target.image.as_ref())),
        }
    }

    fn open_picker(&mut self, button: &gtk::Button, sender: &ComponentSender<Self>) {
        let popover = self.picker.get_or_insert_with(|| {
            let input = sender.input_sender().clone();
            let popover = picker::popover(
                self.open_chat.clone(),
                Some(self.pick_ways.clone()),
                move |pick| input.emit(ComposerMsg::Pick(pick)),
            );
            popover.set_parent(button);
            popover
        });
        popover.popup();
    }

    fn open(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.chat_id = Some(chat_id);
        self.open_chat.set(chat_id);
        self.load_slow_mode(sender);
        self.refresh_sender(sender);
        self.restore_draft(chat_id, sender);
        if !self.is_schedule && self.chat_is(|store, chat| bot::is_bot(store, chat.id)) {
            self.load_commands(sender);
        }
    }

    fn close(&mut self) {
        self.discard_recording();
        let Some(chat_id) = self.chat_id.take() else {
            self.effects.take();
            return;
        };

        self.forget_senders();
        self.typing.cancel(chat_id);
        let change = self.draft_change(chat_id);
        self.effects.take();
        let topic = self.topic();
        self.thread = None;
        self.is_schedule = false;
        self.draft = None;
        self.start_parameter = None;
        self.markup_id = 0;
        self.keyboard = None;
        self.asked_reply = None;
        self.commands = None;
        self.word_generation += 1;
        self.suggest(&[]);
        self.inline.close();
        if let Some(change) = change {
            let id = tdlib::client_id();
            relm4::spawn(async move {
                let _ = drafts::store_draft(chat_id, topic, change, id).await;
            });
        }
        self.text.clear();
        self.set_state(Event::Cancel);
    }

    fn draft_change(&self, chat_id: i64) -> Option<DraftChange> {
        // The draft belongs to the chat itself.
        if self.is_schedule || self.is_saved_elsewhere() {
            return None;
        }
        // One that another app wrote as an article stays: this box doesn't show it.
        let has_stored_draft = self
            .stored_draft(chat_id)
            .is_some_and(|draft| matches!(draft.content, DraftMessageContent::Text(_)));

        draft_change(
            self.draft.as_ref(),
            self.state.is_editing(),
            Draft {
                text: self.text.get(),
                reply_to: self.state.reply_to(),
                effect_id: self.effects.picked_id(),
            },
            has_stored_draft,
        )
    }

    /// Quit: stores the draft and reports back, so TDLib closes after the request.
    fn flush_draft(&self, sender: &ComponentSender<Self>) {
        let draft = self
            .chat_id
            .and_then(|chat_id| Some((chat_id, self.draft_change(chat_id)?)));

        let (topic, id) = (self.topic(), tdlib::client_id());
        sender.oneshot_command(async move {
            if let Some((chat_id, draft)) = draft {
                let _ = drafts::store_draft(chat_id, topic, draft, id).await;
            }
            ComposerCmd::DraftSaved
        });
    }

    fn restore_draft(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        let restore = self.stored_draft(chat_id).and_then(drafts::restore_of);
        let Some(stored) = restore else {
            return;
        };

        self.text.set(&stored.text);
        self.effects.restore(stored.effect_id);
        let reply_to = stored.reply_to.clone();
        self.draft = Some(Draft {
            text: self.text.get(),
            ..stored
        });

        if let Some(reply_to) = reply_to
            && let Some(target) = draft_target(&reply_to)
        {
            let message_id = target.message_id;
            let from_chat_id = target.from_chat_id.unwrap_or(chat_id);
            self.set_state(Event::Reply(ComposeTarget {
                title: gettext("Reply"),
                ..target
            }));
            sender.oneshot_command(async move {
                let replied = match functions::get_message(
                    from_chat_id,
                    message_id,
                    tdlib::client_id(),
                )
                .await
                {
                    Ok(tdlib_rs::enums::Message::Message(replied)) => Some(Box::new(replied)),
                    Err(_) => None,
                };
                ComposerCmd::DraftReply {
                    chat_id,
                    reply_to,
                    replied,
                }
            });
        }
    }

    fn set_draft_reply(&mut self, reply_to: &InputMessageReplyTo, replied: Option<&Message>) {
        let Some(target) = draft_target(reply_to) else {
            return;
        };
        let Some(replied) = replied else {
            self.set_state(Event::ReplyGone(target.message_id));
            return;
        };

        let author = self.store.borrow().full_author(replied);
        self.set_state(Event::ReplyLoaded(compose_target(ReplyTarget {
            message_id: target.message_id,
            author,
            text: MessageBody::of(&replied.content).formatted().cloned(),
            summary: message_body::text_of(replied),
            image: media::media_of(&replied.content).and_then(Media::into_preview),
            quote: target.quote,
            from_chat_id: target.from_chat_id,
        })));
    }

    /// Asks for a preview once the text's links stay the same for a moment. Secret chats get
    /// none, as asking would tell the server what is in them.
    fn check_link(&mut self, sender: &ComponentSender<Self>) {
        let is_shown = !self.state.is_editing()
            && !self.chat_is(|_, chat| matches!(chat.r#type, ChatType::Secret(_)));
        let text = if is_shown {
            self.text.get()
        } else {
            FormattedText::default()
        };
        if self.link.update(&text) {
            let (input, generation) = (sender.input_sender().clone(), self.link.generation);
            glib::timeout_add_local_once(link::DELAY, move || {
                input.emit(ComposerMsg::PreviewLink(generation));
            });
        }
    }

    fn preview_link(&self, generation: u64, sender: &ComponentSender<Self>) {
        if self.link.generation != generation {
            return;
        }
        let (text, options) = (self.text.get(), self.link.options());
        sender.oneshot_command(async move {
            ComposerCmd::LinkPreview {
                generation,
                card: link::fetch(text, options).await.map(Box::new),
            }
        });
    }

    fn notify_typing(&mut self) {
        let Some(chat_id) = self.chat_id.filter(|_| !self.is_schedule) else {
            return;
        };
        let topic = self.topic();
        self.typing.on_text_changed(
            chat_id,
            topic,
            self.text.is_empty(),
            self.state.is_editing(),
        );
    }

    fn start_edit(&mut self, target: EditTarget) {
        if let Some(chat_id) = self.chat_id {
            self.typing.cancel(chat_id);
        }
        self.text.set(&target.text);
        self.set_state(Event::Edit(ComposeTarget {
            message_id: target.message_id,
            title: if target.is_caption {
                gettext("Edit Caption")
            } else {
                gettext("Edit Message")
            },
            markup: markup::preview(Some(&target.text), &target.summary),
            places: markup::preview_places(Some(&target.text)),
            image: target.image,
            edit: Some(Edit {
                original: self.text.get(),
                is_caption: target.is_caption,
                is_text_above: target.is_text_above,
                was_text_above: target.is_text_above,
                media: target.media,
                new_file: None,
            }),
            ..Default::default()
        }));
    }

    /// A file pasted or picked during an edit takes the place of the message's own.
    fn replace_file(&mut self, paths: Vec<PathBuf>, sender: &ComponentSender<Self>) {
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        if self.state.replace_file(path) {
            self.show_target();
        } else {
            let error = gettext("The file of this message can't be changed");
            let _ = sender.output(ComposerOutput::Toast(error));
        }
    }

    fn cancel(&mut self) {
        if self.state.is_editing() {
            self.text.clear();
        }
        self.set_state(Event::Cancel);
    }

    fn send(&mut self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        emoticons::replace_last(&self.text, self.kept_emoticon);
        let text = self.text.get();
        if let Some(forward) = self.state.forward().cloned() {
            self.send_forward(chat_id, text, forward, sender);
            return;
        }

        let edit = self.state.target().and_then(|target| target.edit.as_ref());
        let can_send = edit.map_or(!text.text.is_empty(), |edit| edit.takes(&text));
        if !can_send {
            return;
        }

        self.text.clear();
        self.typing.cancel(chat_id);
        let state = self.state.clone();
        self.set_state(Event::Sent);
        let topic = self.topic();
        let link_options = self.link.options();
        let options = self.take_options();

        if let ComposerState::Edit(target) = state {
            return save_edit(chat_id, target, text, sender);
        }
        let options = message_effect::add_to(options, self.effects.take());
        run(sender, async move {
            let id = tdlib::client_id();
            let content = text_content(parse_markdown(text, id).await, link_options);
            functions::send_message(chat_id, topic, state.reply_to(), options, content, id)
                .await
                .map(drop)
        });
    }

    fn set_forward(&mut self, forward: Forward) {
        self.set_state(Event::Forward(ComposeTarget {
            title: forward.title(),
            markup: forward.markup.clone(),
            places: forward.places.clone(),
            image: forward.image.clone(),
            forward: Some(forward),
            ..Default::default()
        }));
    }

    fn change_forward(&mut self, change: fn(&mut Forward)) {
        if let Some(mut forward) = self.state.forward().cloned() {
            change(&mut forward);
            self.set_forward(forward);
        }
    }

    fn show_target_menu(&self, button: &gtk::Button, x: f64, y: f64) {
        let menu = match (&self.state, self.state.forward()) {
            (_, Some(forward)) => forward_options(forward),
            (ComposerState::Reply(_), None) => reply_options(),
            _ => return,
        };
        popup_menu(Some(button.upcast_ref()), &menu, x, y, &|_| {});
    }

    /// What the sent preview looks like, and which link it is of.
    fn show_link_menu(&self, button: &gtk::Button, x: f64, y: f64) {
        let menu = gio::Menu::new();
        let place = if self.link.is_above_text() {
            gettext("Below the Message")
        } else {
            gettext("Above the Message")
        };
        menu.append(Some(&place), Some("link.place"));
        if let Some(is_large) = self.link.is_large() {
            let size = if is_large {
                gettext("Smaller Media")
            } else {
                gettext("Larger Media")
            };
            menu.append(Some(&size), Some("link.size"));
        }
        for address in self.link.others().take(link::MAX_OTHERS) {
            let shown = address
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            let label = gettext("Preview {link}").replace("{link}", &link::shortened(shown));
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("link.choose"), Some(&address.to_variant()));
            menu.append_item(&item);
        }
        popup_menu(Some(button.upcast_ref()), &menu, x, y, &|_| {});
    }

    /// Asks TDLib first: it would send a reply that it doesn't allow as a plain message.
    fn ask_reply_elsewhere(&self, sender: &ComponentSender<Self>) {
        let (Some(chat_id), ComposerState::Reply(target)) = (self.chat_id, &self.state) else {
            return;
        };
        let from_chat_id = target.from_chat_id.unwrap_or(chat_id);
        let target = Box::new(target.clone());
        sender.oneshot_command(async move {
            match forward::can_reply_elsewhere(from_chat_id, target.message_id).await {
                Ok(()) => ComposerCmd::PickReplyChat {
                    from_chat_id,
                    target,
                },
                Err(reason) => ComposerCmd::Failed(reason),
            }
        });
    }

    fn pick_reply_chat(
        &self,
        from_chat_id: i64,
        target: ComposeTarget,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        let (here, sender) = (self.chat_id, sender.clone());
        let title = gettext("Reply In");
        forward::present(root, &self.store.borrow(), &title, move |chat_id| {
            if Some(chat_id) == here {
                return;
            }
            // Moves there: nothing stays behind in this chat's draft.
            sender.input(ComposerMsg::Cancel);
            let target = Box::new(ComposeTarget {
                from_chat_id: (chat_id != from_chat_id).then_some(from_chat_id),
                ..target.clone()
            });
            let _ = sender.output(ComposerOutput::ReplyIn { chat_id, target });
        });
    }

    fn forward_elsewhere(&self, root: &impl IsA<gtk::Widget>, sender: &ComponentSender<Self>) {
        let Some(forward) = self.state.forward().cloned() else {
            return;
        };
        let (title, sender) = (gettext("Forward To"), sender.clone());
        forward::present(root, &self.store.borrow(), &title, move |chat_id| {
            let forward = Box::new(forward.clone());
            let _ = sender.output(ComposerOutput::ForwardIn { chat_id, forward });
        });
    }

    /// The text goes first, as a message of its own.
    fn send_forward(
        &mut self,
        chat_id: i64,
        text: FormattedText,
        forward: Forward,
        sender: &ComponentSender<Self>,
    ) {
        self.text.clear();
        self.typing.cancel(chat_id);
        self.set_state(Event::Sent);
        let topic = self.topic();
        let link_options = self.link.options();
        let options = self.take_options();

        sender.oneshot_command(async move {
            if !text.text.is_empty() {
                let id = tdlib::client_id();
                let content = text_content(parse_markdown(text, id).await, link_options);
                let options = options.clone();
                let sent =
                    functions::send_message(chat_id, topic.clone(), None, options, content, id);
                if let Err(error) = sent.await {
                    return ComposerCmd::Failed(error.message);
                }
            }
            match forward_messages(forward, chat_id, topic, options).await {
                Ok(()) => ComposerCmd::Done,
                Err(error) => ComposerCmd::Failed(error.to_string()),
            }
        });
    }

    fn is_channel(&self) -> bool {
        let store = self.store.borrow();
        self.chat_id
            .and_then(|id| store.chats.get(&id))
            .is_some_and(permissions::is_channel)
    }

    /// Telegram takes polls in groups and channels, and in private from bots' and own chats.
    fn takes_polls(&self) -> bool {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return false;
        };
        !store::is_private(chat)
            || store.is_saved_messages(chat)
            || store
                .users
                .get(&chat.id)
                .is_some_and(|user| matches!(user.r#type, UserType::Bot(_)))
    }

    fn show_attach_menu(&self, button: &gtk::Button) {
        let menu = gio::Menu::new();
        menu.append(Some(&gettext("Photo or File")), Some("attach.files"));
        menu.append(Some(&gettext("Camera")), Some("attach.camera"));
        if self.takes_polls() {
            menu.append(Some(&gettext("Poll")), Some("attach.poll"));
        }
        menu.append(Some(&gettext("Location")), Some("attach.location"));
        menu.append(Some(&gettext("Contact")), Some("attach.contact"));
        // Its window sends by itself, without asking for a time.
        if !self.is_schedule {
            menu.append(Some(&gettext("Article")), Some("attach.article"));
        }
        popup_menu(Some(button.upcast_ref()), &menu, 0.0, 0.0, &|_| {});
    }

    fn send_content(&mut self, content: InputMessageContent, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let reply = self.state.reply_to();
        if reply.is_some() {
            self.set_state(Event::Sent);
        }
        let (topic, options) = (self.topic(), self.take_options());
        run(sender, async move {
            functions::send_message(chat_id, topic, reply, options, content, tdlib::client_id())
                .await
                .map(drop)
        });
    }

    fn write_gif_caption(
        &self,
        gif: Animation,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        let input = sender.input_sender().clone();
        let ways = self.file_ways();
        gif_caption::present(root, gif, ways, move |gif, caption, delivery| {
            let content = picker::gif_content(gif, Some(caption));
            let send = ComposerMsg::SendContent(Box::new(content));
            input.emit(match delivery {
                Delivery::Now => send,
                delivery => ComposerMsg::Deliver(delivery, Box::new(send)),
            });
        });
    }

    fn write_article(&self, root: &impl IsA<gtk::Widget>, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let (reply, topic) = (self.state.reply_to(), self.topic());
        let input = sender.input_sender().clone();
        article::present(root, None, chat_id, move |content| {
            let (reply, topic, input) = (reply.clone(), topic.clone(), input.clone());
            Box::pin(async move {
                let id = tdlib::client_id();
                functions::send_message(chat_id, topic, reply.clone(), None, content, id).await?;
                if reply.is_some() {
                    input.emit(ComposerMsg::ArticleSent(chat_id));
                }
                Ok(())
            })
        });
    }

    fn edit_article(&self, root: &impl IsA<gtk::Widget>, target: &EditTarget) {
        let (Some(chat_id), message_id) = (self.chat_id, target.message_id) else {
            return;
        };
        article::present(root, target.rich.as_deref(), chat_id, move |content| {
            Box::pin(async move {
                let id = tdlib::client_id();
                functions::edit_message_text(chat_id, message_id, content, id)
                    .await
                    .map(drop)
            })
        });
    }

    /// What is typed goes with the picked files. It stays here too, until they are sent.
    fn caption(&self) -> Option<FormattedText> {
        let is_comment = self.state.forward().is_some();
        (!is_comment && !self.text.is_empty()).then(|| self.text.get())
    }

    fn send_files(&mut self, mut attachments: Attachments, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let mut reply = self.state.reply_to();

        if self.caption().is_some() {
            self.text.clear();
            self.typing.cancel(chat_id);
        }
        if reply.is_some() {
            self.set_state(Event::Sent);
        }
        let (topic, options) = (self.topic(), self.take_options());
        run(sender, async move {
            let id = tdlib::client_id();
            let mut effect_id = attachments.effect_id;
            let caption = std::mem::take(&mut attachments.caption);
            let caption = if caption.text.is_empty() {
                None
            } else {
                Some(parse_markdown(caption, id).await)
            };
            // One after another, so they arrive in this order; only the first is a reply.
            let messages = gio::spawn_blocking(move || attachments.into_messages(caption)).await;
            for mut contents in messages.map_err(|_| attach::unreadable())? {
                let (topic, reply) = (topic.clone(), reply.take());
                let options =
                    message_effect::add_to(options.clone(), std::mem::take(&mut effect_id));
                if contents.len() > 1 {
                    functions::send_message_album(chat_id, topic, reply, options, contents, id)
                        .await?;
                } else if let Some(content) = contents.pop() {
                    functions::send_message(chat_id, topic, reply, options, content, id).await?;
                }
            }
            Ok(())
        });
    }

    fn is_mic(&self) -> bool {
        !self.has_recording() && self.text.is_empty() && !self.state.sends_alone()
    }

    fn button_mode(&self) -> ButtonMode {
        let is_recorder = self.is_mic() || self.is_held;
        match (is_recorder, self.records_video) {
            (false, _) => ButtonMode::Send,
            (true, false) => ButtonMode::Voice,
            (true, true) => ButtonMode::Video,
        }
    }

    /// Shown over the chat while something is recorded.
    pub fn overlays(&self) -> [gtk::Widget; 2] {
        [
            self.circle.root.clone().upcast(),
            self.lock_hint.clone().upcast(),
        ]
    }

    fn hold(&mut self, hold: Hold, sender: &ComponentSender<Self>) {
        match hold {
            Hold::Start => {
                self.start_recording(sender);
                self.is_held = self.recorder.is_some();
            }
            Hold::Lock => self.is_held = false,
            Hold::Release if self.is_held && self.elapsed >= record::SHORTEST => {
                self.is_held = false;
                self.stop_recording(sender);
            }
            Hold::Release | Hold::Cancel if self.is_held => self.discard_recording(),
            Hold::Release | Hold::Cancel => {}
        }
    }

    fn start_recording(&mut self, sender: &ComponentSender<Self>) {
        let is_video = self.records_video;
        if !self.chat_is(|store, chat| store.can_record(chat, is_video)) {
            let refusal = if is_video {
                gettext("Sending video messages isn't allowed in this group.")
            } else {
                gettext("Sending voice messages isn't allowed in this group.")
            };
            let _ = sender.output(ComposerOutput::Toast(refusal));
            return;
        }

        player::pause();
        self.elapsed = self.length_so_far();
        *self.levels.borrow_mut() = VecDeque::from([0; LEVEL_BARS]);
        let input = sender.input_sender().clone();
        let on_event = move |event| input.emit(ComposerMsg::Recorded(event));
        match Recording::start(is_video, &self.circle, self.elapsed, on_event) {
            Ok(recorder) => {
                self.recorder = Some(recorder);
                self.ask_whether_welcome(sender);
            }
            Err(error) => {
                let _ = sender.output(ComposerOutput::Toast(error));
            }
        }
    }

    /// Premium users may refuse voice and video messages.
    fn ask_whether_welcome(&self, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) else {
            return;
        };
        let ChatType::Private(ChatTypePrivate { user_id }) = chat.r#type else {
            return;
        };
        let refusal = gettext("{name} doesn't accept voice and video messages")
            .replace("{name}", &chat.title);
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let info = tdlib::call(functions::get_user_full_info(user_id, tdlib::client_id()));
            if let Ok(tdlib_rs::enums::UserFullInfo::UserFullInfo(info)) = info.await
                && info.has_restricted_voice_and_video_note_messages
            {
                sender.input(ComposerMsg::CancelRecording);
                let _ = sender.output(ComposerOutput::Toast(refusal));
            }
        });
    }

    /// The file is finished (Done) only after the end of stream reaches the bus.
    fn stop_recording(&mut self, sender: &ComponentSender<Self>) {
        let is_video = self.recorder.as_ref().is_some_and(Recording::is_video);
        if is_video && self.elapsed.is_zero() {
            return self.discard_recording();
        }
        if !self.recorder.as_ref().is_some_and(Recording::stop) {
            self.discard_recording();
            let _ = sender.output(ComposerOutput::Toast(gettext("Could not stop recording")));
        }
    }

    fn discard_recording(&mut self) {
        self.is_held = false;
        self.discard_review();
        self.drop_recorder();
    }

    fn drop_recorder(&mut self) {
        if let Some(recorder) = self.recorder.take() {
            recorder.cancel();
            self.stop_typing();
        }
    }

    fn stop_typing(&mut self) {
        if let Some(chat_id) = self.chat_id {
            self.typing.cancel(chat_id);
        }
    }

    fn recorded(&mut self, event: record::Event, sender: &ComponentSender<Self>) {
        let Some(is_video) = self.recorder.as_ref().map(Recording::is_video) else {
            return;
        };

        match event {
            record::Event::Level { level, elapsed } => {
                let mut levels = self.levels.borrow_mut();
                if levels.len() == LEVEL_BARS {
                    levels.pop_front();
                }
                levels.push_back(level);
                drop(levels);
                self.elapsed = self.length_so_far() + elapsed;
                if let Some(chat_id) = self.chat_id.filter(|_| !self.is_schedule) {
                    let topic = self.topic();
                    self.typing.on_recording(chat_id, topic, is_video);
                }
                if is_video && self.elapsed >= MAX_DURATION {
                    self.is_held = false;
                    self.stop_recording(sender);
                }
            }
            record::Event::Done(take) => {
                self.recorder = None;
                self.is_held = false;
                self.stop_typing();
                match take {
                    take if self.pauses || self.so_far.is_some() => {
                        self.add_recording(take, sender);
                    }
                    take => sender.input(ComposerMsg::SendTake(take)),
                }
            }
            record::Event::Failed(error) => {
                self.drop_recorder();
                if !self.review_so_far() {
                    self.discard_recording();
                }
                let _ = sender.output(ComposerOutput::Toast(error));
            }
        }
    }

    fn send_take(&mut self, take: &Take, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            take.discard();
            return;
        };
        let reply = self.state.reply_to();

        if reply.is_some() {
            self.set_state(Event::Sent);
        }
        let (topic, options, content) = (self.topic(), self.take_options(), take.content());
        run(sender, async move {
            functions::send_message(chat_id, topic, reply, options, content, tdlib::client_id())
                .await
                .map(drop)
        });
    }

    fn join(&self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };

        run(sender, join::join(chat_id));
    }
}

/// What a click on the bar above the text offers.
fn target_options(state: &ComposerState) -> String {
    match state {
        ComposerState::Forward(_) => gettext("Forwarding Options"),
        ComposerState::Reply(_) => gettext("Reply Options"),
        ComposerState::Idle | ComposerState::Edit(_) => String::new(),
    }
}

fn reply_options() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some(&gettext("Show Message")), Some("reply.show"));
    menu.append(
        Some(&gettext("Reply in Another Chat")),
        Some("reply.elsewhere"),
    );
    menu
}

fn forward_options(forward: &Forward) -> gio::Menu {
    let menu = gio::Menu::new();
    let sender = if forward.hides_sender {
        gettext("Show Sender Name")
    } else {
        gettext("Hide Sender Name")
    };
    menu.append(Some(&sender), Some("forward.sender"));
    if forward.has_caption {
        let caption = if forward.hides_caption {
            gettext("Show Caption")
        } else {
            gettext("Hide Caption")
        };
        menu.append(Some(&caption), Some("forward.caption"));
    }
    menu.append(
        Some(&gettext("Change Recipient")),
        Some("forward.recipient"),
    );
    menu
}

/// A click with either button opens a menu where the pointer is, a key opens it at the start.
fn connect_options(button: &gtk::Button, open: impl Fn(f64, f64) + Clone + 'static) {
    let place = Rc::new(Cell::new((0.0, 0.0)));
    let press = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let pressed = place.clone();
    press.connect_pressed(move |_, _, x, y| pressed.set((x, y)));
    button.add_controller(press);

    let menu = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let open_here = open.clone();
    menu.connect_pressed(move |_, _, x, y| open_here(x, y));
    button.add_controller(menu);

    button.connect_clicked(move |_| {
        let (x, y) = place.take();
        open(x, y);
    });
}

fn compose_target(target: ReplyTarget) -> ComposeTarget {
    let text = match &target.quote {
        Some(quote) => Some(&quote.text),
        None => target.text.as_ref(),
    };
    ComposeTarget {
        message_id: target.message_id,
        title: gettext("Reply to {author}").replace("{author}", &target.author),
        markup: markup::preview(text, &target.summary),
        places: markup::preview_places(text),
        quote: target.quote,
        image: target.image,
        from_chat_id: target.from_chat_id,
        ..Default::default()
    }
}

/// A stored draft's reply, whose message is still to be loaded.
fn draft_target(reply_to: &InputMessageReplyTo) -> Option<ComposeTarget> {
    let (message_id, quote, from_chat_id) = match reply_to {
        InputMessageReplyTo::Message(reply) => (reply.message_id, &reply.quote, None),
        InputMessageReplyTo::ExternalMessage(reply) => {
            (reply.message_id, &reply.quote, Some(reply.chat_id))
        }
        InputMessageReplyTo::Story(_) => return None,
    };
    Some(ComposeTarget {
        message_id,
        quote: quote.clone(),
        from_chat_id,
        ..Default::default()
    })
}

/// Escape cancels a reply or edit. In the empty text
/// Arrow up edits the last message, with Ctrl it picks an older one to reply to (Arrow down a
/// newer one), and Arrow right opens the chat's info.
fn composer_key(
    sender: &ComponentSender<Composer>,
    is_composing: &Cell<bool>,
    is_empty: bool,
    key: gdk::Key,
    state: gdk::ModifierType,
) -> glib::Propagation {
    if key == gdk::Key::Escape && is_composing.get() {
        sender.input(ComposerMsg::Cancel);
        return glib::Propagation::Stop;
    }

    let is_plain = (state & gtk::accelerator_get_default_mod_mask()).is_empty();
    if is_empty && is_plain {
        let output = match key {
            gdk::Key::Right | gdk::Key::KP_Right => Some(ComposerOutput::OpenInfo),
            gdk::Key::Left | gdk::Key::KP_Left => Some(ComposerOutput::StepBack),
            _ => None,
        };
        if let Some(output) = output {
            let _ = sender.output(output);
            return glib::Propagation::Stop;
        }
        if let Some(step) = Step::of(key) {
            sender.input(ComposerMsg::Step(step));
            return glib::Propagation::Stop;
        }
    }

    let is_control =
        state & gtk::accelerator_get_default_mod_mask() == gdk::ModifierType::CONTROL_MASK;
    let is_up = matches!(key, gdk::Key::Up | gdk::Key::KP_Up);
    let is_down = matches!(key, gdk::Key::Down | gdk::Key::KP_Down);
    if is_empty && is_control && (is_up || is_down) {
        sender.input(ComposerMsg::StepReply { is_older: is_up });
        return glib::Propagation::Stop;
    }

    if !is_send_key(key, state) {
        return glib::Propagation::Proceed;
    }
    sender.input(ComposerMsg::Send);
    glib::Propagation::Stop
}

/// Enter, or Ctrl+Enter if the user wants plain lines.
fn is_send_key(key: gdk::Key, state: gdk::ModifierType) -> bool {
    matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
        && !state.contains(gdk::ModifierType::SHIFT_MASK)
        && (state.contains(gdk::ModifierType::CONTROL_MASK) || !preferences::load().sends_with_ctrl)
}

fn compose_icon(state: &ComposerState) -> &'static str {
    match state {
        ComposerState::Edit(_) => "ggram-edit-symbolic",
        ComposerState::Forward(_) => "ggram-forward-symbolic",
        _ => "ggram-reply-symbolic",
    }
}

fn text_content(
    text: FormattedText,
    link_preview_options: Option<LinkPreviewOptions>,
) -> InputMessageContent {
    InputMessageContent::InputMessageText(InputMessageText {
        text,
        link_preview_options,
        clear_draft: true,
    })
}

/// Fires a request whose only interesting result is an error.
fn run<T: Send + 'static>(
    sender: &ComponentSender<Composer>,
    request: impl Future<Output = Result<T, Error>> + Send + 'static,
) {
    sender.oneshot_command(async move {
        match request.await {
            Ok(_) => ComposerCmd::Done,
            Err(error) => ComposerCmd::Failed(error.message),
        }
    });
}

fn save_edit(
    chat_id: i64,
    target: ComposeTarget,
    text: FormattedText,
    sender: &ComponentSender<Composer>,
) {
    let edit = target.edit.unwrap_or_default();
    let edited = edit.media.as_ref().map(|media| media.message_id);
    let running = edit.begin(chat_id);
    if let Some(message_id) = edited.filter(|_| running.is_some()) {
        let _ = sender.output(ComposerOutput::MediaEditChanged {
            chat_id,
            message_id,
        });
    }
    sender.oneshot_command(async move {
        let client = tdlib::client_id();
        let saved = edit.save(chat_id, target.message_id, text, client, running);
        ComposerCmd::EditDone {
            chat_id,
            message_id: edited,
            error: saved.await.err().map(|error| error.message),
        }
    });
}

type MenuAction = (&'static str, fn() -> ComposerMsg);

fn add_menu_actions(root: &impl IsA<gtk::Widget>, sender: &ComponentSender<Composer>) {
    const ATTACH: &[MenuAction] = &[
        ("files", || ComposerMsg::PickFiles),
        ("camera", || ComposerMsg::Camera),
        ("poll", || ComposerMsg::Poll),
        ("location", || ComposerMsg::Location),
        ("contact", || ComposerMsg::Contact),
        ("article", || ComposerMsg::Article),
    ];
    const FORWARD: &[MenuAction] = &[
        ("sender", || ComposerMsg::ToggleForwardSender),
        ("caption", || ComposerMsg::ToggleForwardCaption),
        ("recipient", || ComposerMsg::ForwardElsewhere),
    ];
    const REPLY: &[MenuAction] = &[
        ("show", || ComposerMsg::ShowReplied),
        ("elsewhere", || ComposerMsg::ReplyElsewhere),
    ];
    const LINK: &[MenuAction] = &[
        ("place", || ComposerMsg::ToggleLinkPlace),
        ("size", || ComposerMsg::ToggleLinkSize),
    ];
    for (group_name, actions) in [
        ("attach", ATTACH),
        ("forward", FORWARD),
        ("reply", REPLY),
        ("link", LINK),
    ] {
        let group = gio::SimpleActionGroup::new();
        for &(name, msg) in actions {
            let action = gio::SimpleAction::new(name, None);
            let sender = sender.clone();
            action.connect_activate(move |_, _| sender.input(msg()));
            group.add_action(&action);
        }
        if group_name == "link" {
            let choose = gio::SimpleAction::new("choose", Some(glib::VariantTy::STRING));
            let sender = sender.clone();
            choose.connect_activate(move |_, address| {
                if let Some(address) = address.and_then(glib::Variant::get) {
                    sender.input(ComposerMsg::ChooseLink(address));
                }
            });
            group.add_action(&choose);
        }
        root.insert_action_group(group_name, Some(&group));
    }
}
