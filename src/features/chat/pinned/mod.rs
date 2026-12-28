mod geometry;
mod requests;
mod window;

use gettextrs::gettext;
use std::future::Future;

use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{Component, ComponentParts, ComponentSender, gtk};
use tdlib_rs::types::{Error, File, FormattedText, Message};

use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE, places_in};
use crate::components::widgets::{
    MenuEntry, PlainAction, add_context_menu, confirm, fill_menu, plain_actions,
};
use crate::features::media;
use crate::modules::message_body;
use crate::modules::store::SharedStore;
use geometry::{next_pinned_index, pinned_title};
use window::PinnedWindow;

/// The design's 36 px thumbnail of the pinned message's picture.
const THUMBNAIL_SIZE: i32 = 36;

pub struct PinnedBar {
    store: SharedStore,
    chat_id: Option<i64>,
    topic_id: Option<i32>,
    /// Message id, one-line text and the picture to show, newest first.
    messages: Vec<(i64, FormattedText, Option<File>)>,
    /// The same as they are, for the window.
    whole: Vec<Message>,
    window: Option<PinnedWindow>,
    index: usize,
    /// "Hide" on a bar the user can't unpin: gone until the chat is opened again.
    is_hidden: bool,
    thumbnail: gtk::Picture,
    text: gtk::Label,
    text_places: EmojiLabel,
    menu: gio::Menu,
}

#[derive(Debug)]
pub enum PinnedMsg {
    /// A chat, or one topic of it.
    Open(i64, Option<i32>),
    Close,
    ChatChanged,
    /// A message of the open chat was pinned or unpinned.
    PinChanged,
    Deleted(Vec<i64>),
    Pin(i64),
    Unpin(i64),
    Jump,
    /// Picked in the window.
    JumpTo(i64),
    Button,
    RequestUnpin,
    RequestUnpinAll,
    /// The button of the window: unpins or hides all, as the user may.
    All,
    Hide,
    ConfirmUnpin(i64),
    ConfirmUnpinAll,
}

#[derive(Debug)]
pub enum PinnedOutput {
    JumpTo(i64),
    Toast(String),
}

#[derive(Debug)]
pub enum PinnedCmd {
    Loaded {
        chat_id: i64,
        topic_id: Option<i32>,
        messages: Vec<Message>,
    },
    Reload(i64),
    Failed(String),
    Done,
}

/// The entry of the message menu that pins or unpins; its actions live in the history.
pub fn menu_entry(message_id: i64, is_pinned: bool, can_pin: bool) -> Option<MenuEntry> {
    let (label, action) = if is_pinned {
        (gettext("Unpin"), "msg.unpin")
    } else {
        (gettext("Pin"), "msg.pin")
    };
    can_pin.then_some(MenuEntry {
        label,
        action,
        target: Some(message_id.into()),
    })
}

const BAR_ACTIONS: &[PlainAction<PinnedMsg>] = &[
    PlainAction {
        name: "unpin",
        msg: || PinnedMsg::RequestUnpin,
    },
    PlainAction {
        name: "unpin-all",
        msg: || PinnedMsg::RequestUnpinAll,
    },
    PlainAction {
        name: "hide",
        msg: || PinnedMsg::Hide,
    },
];

#[relm4::component(pub)]
impl Component for PinnedBar {
    type Init = SharedStore;
    type Input = PinnedMsg;
    type Output = PinnedOutput;
    type CommandOutput = PinnedCmd;

    view! {
        gtk::Box {
            add_css_class: "pinned-bar",
            #[watch]
            set_visible: model.is_visible(),

            gtk::Button {
                add_css_class: "flat",
                add_css_class: "pinned-content",
                set_hexpand: true,
                connect_clicked => PinnedMsg::Jump,

                gtk::Box {
                    set_spacing: 10,
                    set_valign: gtk::Align::Center,

                    #[local_ref]
                    thumbnail -> gtk::Picture {
                        add_css_class: "pinned-thumbnail",
                        set_overflow: gtk::Overflow::Hidden,
                        set_content_fit: gtk::ContentFit::Cover,
                        set_width_request: THUMBNAIL_SIZE,
                        set_height_request: THUMBNAIL_SIZE,
                        set_valign: gtk::Align::Center,
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Vertical,
                        set_valign: gtk::Align::Center,
                        set_hexpand: true,

                        gtk::Label {
                            add_css_class: "pinned-title",
                            add_css_class: "accent",
                            set_xalign: 0.0,
                            #[watch]
                            set_label: &model.title(),
                        },

                        #[local_ref]
                        text_root -> gtk::Overlay {},
                    },
                },
            },

            gtk::Button {
                add_css_class: "flat",
                add_css_class: "pinned-button",
                set_valign: gtk::Align::Center,
                set_icon_name: "ggram-pin-symbolic",
                #[watch]
                set_tooltip_text: Some(&model.button_label()),
                #[watch]
                update_property: &[gtk::accessible::Property::Label(&model.button_label())],
                connect_clicked => PinnedMsg::Button,
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let text = gtk::Label::builder()
            .css_classes(["pinned-text"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let model = PinnedBar {
            store,
            chat_id: None,
            topic_id: None,
            messages: Vec::new(),
            whole: Vec::new(),
            window: None,
            index: 0,
            is_hidden: false,
            thumbnail: gtk::Picture::new(),
            text_places: EmojiLabel::new(&text, PREVIEW_SIDE),
            text,
            menu: gio::Menu::new(),
        };
        let thumbnail = &model.thumbnail;
        let text_root = &model.text_places.root;
        let widgets = view_output!();

        let emit = {
            let sender = sender.clone();
            move |msg| sender.input(msg)
        };
        root.insert_action_group("pinbar", Some(&plain_actions(BAR_ACTIONS, emit)));
        add_context_menu(&root, &model.menu);

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: PinnedMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            PinnedMsg::Open(chat_id, topic_id) => {
                self.chat_id = Some(chat_id);
                self.topic_id = topic_id;
                self.load(&sender);
            }
            PinnedMsg::Close => {
                self.chat_id = None;
                self.messages.clear();
                self.whole.clear();
                self.is_hidden = false;
                self.sync(&sender);
            }
            PinnedMsg::ChatChanged => self.sync(&sender),
            PinnedMsg::PinChanged => self.load(&sender),
            PinnedMsg::Deleted(ids) => {
                if self.messages.iter().any(|(id, _, _)| ids.contains(id)) {
                    self.load(&sender);
                }
            }
            PinnedMsg::Pin(message_id) => self.pin(message_id, true, &sender),
            PinnedMsg::Unpin(message_id) | PinnedMsg::ConfirmUnpin(message_id) => {
                self.pin(message_id, false, &sender);
            }
            PinnedMsg::Jump => {
                let Some(&(message_id, _, _)) = self.messages.get(self.index) else {
                    return;
                };
                self.index = next_pinned_index(self.index, self.messages.len());
                self.sync(&sender);
                let _ = sender.output(PinnedOutput::JumpTo(message_id));
            }
            PinnedMsg::JumpTo(message_id) => {
                let index = self.messages.iter().position(|it| it.0 == message_id);
                self.index = index.unwrap_or(self.index);
                self.sync(&sender);
                let _ = sender.output(PinnedOutput::JumpTo(message_id));
            }
            PinnedMsg::Button => match self.messages.len() {
                0 => {}
                1 => self.request_unpin(root, &sender),
                _ => {
                    self.fill_window(&sender);
                    if let Some(window) = &self.window {
                        window.present(root);
                    }
                }
            },
            PinnedMsg::RequestUnpin => self.request_unpin(root, &sender),
            PinnedMsg::RequestUnpinAll => {
                let sender = sender.clone();
                confirm(
                    root,
                    &gettext("Unpin All Messages?"),
                    &gettext("All pinned messages will be unpinned for everyone in this chat"),
                    &gettext("_Unpin"),
                    move || sender.input(PinnedMsg::ConfirmUnpinAll),
                );
            }
            PinnedMsg::Hide => self.is_hidden = true,
            PinnedMsg::All => {
                sender.input(if self.can_pin() {
                    PinnedMsg::RequestUnpinAll
                } else {
                    PinnedMsg::Hide
                });
            }
            PinnedMsg::ConfirmUnpinAll => self.unpin_all(&sender),
        }

        self.update_view(widgets, sender);
    }

    fn update_cmd(&mut self, cmd: PinnedCmd, sender: ComponentSender<Self>, _root: &Self::Root) {
        match cmd {
            PinnedCmd::Loaded {
                chat_id,
                topic_id,
                messages,
            } => {
                if self.chat_id == Some(chat_id) && self.topic_id == topic_id {
                    self.set_messages(&messages, &sender);
                }
            }
            PinnedCmd::Reload(chat_id) => {
                if self.chat_id == Some(chat_id) {
                    self.load(&sender);
                }
            }
            PinnedCmd::Failed(error) => {
                let _ = sender.output(PinnedOutput::Toast(error));
            }
            PinnedCmd::Done => {}
        }
    }
}

impl PinnedBar {
    fn is_visible(&self) -> bool {
        !self.messages.is_empty() && !self.is_hidden
    }

    fn title(&self) -> String {
        if self.messages.is_empty() {
            return String::new();
        }
        pinned_title(self.index, self.messages.len())
    }

    fn can_pin(&self) -> bool {
        let store = self.store.borrow();
        self.chat_id
            .and_then(|id| store.chats.get(&id))
            .is_some_and(|chat| store.can_pin(chat))
    }

    fn button_label(&self) -> String {
        match self.messages.len() {
            0 | 1 if self.can_pin() => gettext("Unpin Message"),
            0 | 1 => gettext("Hide Pinned Message"),
            _ => gettext("Pinned Messages"),
        }
    }

    /// The picture is decoded on a worker thread; the bar syncs again once it is cached.
    fn show_thumbnail(&self, sender: &ComponentSender<Self>) {
        let file = self
            .messages
            .get(self.index)
            .and_then(|(_, _, file)| file.as_ref());
        let texture = file.and_then(|file| {
            let sender = sender.clone();
            media::texture(
                file,
                (THUMBNAIL_SIZE, THUMBNAIL_SIZE),
                &self.thumbnail,
                move || {
                    sender.input(PinnedMsg::ChatChanged);
                },
            )
        });
        self.thumbnail.set_paintable(texture.as_ref());
        self.thumbnail.set_visible(file.is_some());
    }

    fn load(&self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let topic_id = self.topic_id;

        sender.oneshot_command(async move {
            PinnedCmd::Loaded {
                chat_id,
                topic_id,
                messages: requests::load(chat_id, topic_id).await,
            }
        });
    }

    /// The bar stays on the same message if it is still pinned.
    fn set_messages(&mut self, messages: &[Message], sender: &ComponentSender<Self>) {
        let current_id = self.messages.get(self.index).map(|(id, _, _)| *id);
        self.messages = messages
            .iter()
            .map(|m| {
                (
                    m.id,
                    message_body::formatted_snippet(&media::preview_text(m)),
                    media::media_of(&m.content)
                        .filter(|media| !media.is_hidden)
                        .and_then(|media| media.image),
                )
            })
            .collect();
        self.index = current_id
            .and_then(|id| {
                self.messages
                    .iter()
                    .position(|(entry_id, _, _)| *entry_id == id)
            })
            .unwrap_or_default();
        self.whole = messages.to_vec();
        self.sync(sender);
        if self.window.as_ref().is_some_and(PinnedWindow::is_open) {
            self.fill_window(sender);
        }
    }

    fn fill_window(&mut self, sender: &ComponentSender<Self>) {
        let can_unpin = self.can_pin();
        let window = self.window.get_or_insert_with(|| {
            let (picks, all) = (sender.input_sender().clone(), sender.input_sender().clone());
            PinnedWindow::new(
                &self.store,
                move |message_id| picks.emit(PinnedMsg::JumpTo(message_id)),
                move || all.emit(PinnedMsg::All),
            )
        });
        match self.chat_id {
            Some(chat_id) if !self.whole.is_empty() => {
                window.show(&self.store, chat_id, &self.whole, can_unpin);
            }
            _ => window.close(),
        }
    }

    fn show_text(&self) {
        let message = self.messages.get(self.index);
        let text = message.map(|(_, text, _)| text.clone()).unwrap_or_default();
        self.text.set_label(&text.text);
        self.text_places.bind(places_in(&text));
    }

    /// Refreshes the text, the thumbnail and the context menu; nothing else calls it, so scrolling
    /// never does.
    fn sync(&self, sender: &ComponentSender<Self>) {
        self.show_text();
        self.show_thumbnail(sender);

        let count = self.messages.len();
        if count == 0 {
            fill_menu(&self.menu, &[]);
            return;
        }
        let (label, action) = match (self.can_pin(), count == 1) {
            (true, true) => (gettext("Unpin Message"), "pinbar.unpin"),
            (true, false) => (gettext("Unpin All Messages"), "pinbar.unpin-all"),
            (false, true) => (gettext("Hide Pinned Message"), "pinbar.hide"),
            (false, false) => (gettext("Hide Pinned Messages"), "pinbar.hide"),
        };
        let entry = MenuEntry {
            label,
            action,
            target: None,
        };
        fill_menu(&self.menu, &[entry]);
    }

    /// Unpins the only pinned message after a confirmation, or hides the bar when the
    /// user may not unpin.
    fn request_unpin(&mut self, root: &gtk::Box, sender: &ComponentSender<Self>) {
        let Some(&(message_id, _, _)) = self.messages.get(self.index) else {
            return;
        };
        if !self.can_pin() {
            self.is_hidden = true;
            return;
        }

        let sender = sender.clone();
        confirm(
            root,
            &gettext("Unpin Message?"),
            &gettext("The message will be unpinned for everyone in this chat"),
            &gettext("_Unpin"),
            move || sender.input(PinnedMsg::ConfirmUnpin(message_id)),
        );
    }

    fn pin(&self, message_id: i64, is_pinned: bool, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };

        if is_pinned {
            run(sender, requests::pin(chat_id, message_id));
        } else {
            run(sender, requests::unpin(chat_id, message_id));
        }
    }

    fn unpin_all(&self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let topic_id = self.topic_id;

        sender.oneshot_command(async move {
            match requests::unpin_all(chat_id, topic_id).await {
                Ok(()) => PinnedCmd::Reload(chat_id),
                Err(error) => PinnedCmd::Failed(error.message),
            }
        });
    }
}

fn run(
    sender: &ComponentSender<PinnedBar>,
    request: impl Future<Output = Result<(), Error>> + Send + 'static,
) {
    sender.oneshot_command(async move {
        match request.await {
            Ok(()) => PinnedCmd::Done,
            Err(error) => PinnedCmd::Failed(error.message),
        }
    });
}
