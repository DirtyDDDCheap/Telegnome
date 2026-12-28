//! A chat in a window of its own. A chat is open in one place at a time: two message boxes would
//! overwrite each other's draft.

use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, adw, gtk,
};

use super::{delete_toast, keys, text_toast};
use crate::components::links;
use crate::components::widgets::close_dialogs_on_outside_click;
use crate::features::chat::{ChatPage, ChatPageMsg, ChatPageOutput};
use crate::features::chat_removal::{self, Removal};
use crate::features::media::viewer;
use crate::features::picker::dock;
use crate::modules::store::SharedStore;

const WIDTH: i32 = 640;
const HEIGHT: i32 = 720;

/// Closing one only empties and hides it, and the next chat takes it over: answers and timers may
/// reach its page long after.
pub struct ChatWindow {
    store: SharedStore,
    /// `None` while the window is closed.
    chat_id: Option<i64>,
    page: Controller<ChatPage>,
    /// The Undo toast of a deleted message, while it is shown.
    delete_toast: Option<adw::Toast>,
    title: String,
    is_closing: bool,
}

#[derive(Debug)]
pub enum ChatWindowMsg {
    Open(i64),
    Page(ChatPageMsg),
    Answer(ChatPageOutput),
    Toast(String),
    /// Stores the draft; `Closed` follows.
    Close,
    /// Stores nothing: the account is gone.
    Drop,
}

#[derive(Debug)]
pub enum ChatWindowOutput {
    Closing,
    /// Nothing is left to store.
    Closed,
    OpenChat(i64),
    OpenTopics(i64),
    CreateGroup(i64),
    OpenCommunity(i64),
    SearchTag(String, i64),
    OpenMessage {
        chat_id: i64,
        message_id: i64,
    },
    Remove(Removal),
    /// One of [`MAIN_ACTIONS`].
    Main(&'static str),
}

/// The actions of the main window whose shortcuts work here too.
const MAIN_ACTIONS: &[&str] = &[
    QUIT,
    "shortcuts",
    "quick-search",
    "search",
    "settings",
    "sticker-settings",
    "saved-messages",
    "new-group",
    "lock",
];

pub(super) const QUIT: &str = "quit";

#[relm4::component(pub)]
impl Component for ChatWindow {
    type Init = SharedStore;
    type Input = ChatWindowMsg;
    type Output = ChatWindowOutput;
    type CommandOutput = ();

    view! {
        adw::ApplicationWindow {
            #[watch]
            set_title: Some(&model.title),
            set_default_size: (WIDTH, HEIGHT),
            set_width_request: 360,
            set_height_request: 294,

            gtk::Overlay {
                add_css_class: viewer::STAGE_CLASS,

                #[wrap(Some)]
                #[name = "toasts"]
                set_child = &adw::ToastOverlay {
                    set_child: Some(model.page.widget()),
                },
            },
        }
    }

    fn init(
        store: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let page = ChatPage::builder()
            .launch(store.clone())
            .forward(sender.input_sender(), ChatWindowMsg::Answer);
        let model = Self {
            store,
            chat_id: None,
            page,
            delete_toast: None,
            title: String::new(),
            is_closing: false,
        };
        let widgets = view_output!();

        root.set_application(Some(&relm4::main_application()));
        close_dialogs_on_outside_click(&root);
        let panel_breakpoint = dock::add_breakpoint(&root, model.page.widget());
        panel_breakpoint.set_sidebar_width(0);
        dock::install_resize(model.page.widget(), panel_breakpoint);
        let chat = model.page.sender().clone();
        add_actions(&root, &chat, &sender);
        keys::install(
            &root,
            keys::Keys {
                chat_page: model.page.widget().clone().upcast(),
                shown: model.page.model().shown(),
                chat,
                main: None,
            },
        );
        let (output, input) = (
            sender.output_sender().clone(),
            sender.input_sender().clone(),
        );
        let removal = chat_removal::actions(
            &root,
            model.store.clone(),
            move |removal| output.emit(ChatWindowOutput::Remove(removal)),
            move |error| input.emit(ChatWindowMsg::Toast(error)),
        );
        root.insert_action_group(chat_removal::ACTION_GROUP, Some(&removal));
        let input = sender.input_sender().clone();
        root.connect_close_request(move |_| {
            input.emit(ChatWindowMsg::Close);
            glib::Propagation::Stop
        });
        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: ChatWindowMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            ChatWindowMsg::Open(chat_id) => {
                self.dismiss_delete_toast();
                viewer::dismiss();
                let was_closed = self.chat_id.replace(chat_id).is_none();
                self.is_closing = false;
                self.page.emit(ChatPageMsg::Open(chat_id));
                if was_closed {
                    root.present();
                    self.page.emit(ChatPageMsg::FocusComposer);
                }
            }
            ChatWindowMsg::Page(msg) => self.page.emit(msg),
            ChatWindowMsg::Answer(answer) => match answer {
                ChatPageOutput::Toast(text) => widgets.toasts.add_toast(text_toast(&text)),
                ChatPageOutput::DeletePending(message_id) => {
                    let toast = delete_toast(self.page.sender(), message_id);
                    widgets.toasts.add_toast(toast.clone());
                    self.delete_toast = Some(toast);
                }
                ChatPageOutput::OpenChat(chat_id) => {
                    let _ = sender.output(ChatWindowOutput::OpenChat(chat_id));
                }
                ChatPageOutput::CreateGroup(user_id) => {
                    let _ = sender.output(ChatWindowOutput::CreateGroup(user_id));
                }
                ChatPageOutput::OpenTopics(chat_id) => {
                    let _ = sender.output(ChatWindowOutput::OpenTopics(chat_id));
                }
                ChatPageOutput::OpenCommunity(id) => {
                    let _ = sender.output(ChatWindowOutput::OpenCommunity(id));
                }
                ChatPageOutput::Back => sender.input(ChatWindowMsg::Close),
                ChatPageOutput::DraftSaved if self.is_closing => {
                    self.is_closing = false;
                    self.chat_id = None;
                    let _ = sender.output(ChatWindowOutput::Closed);
                }
                ChatPageOutput::DraftSaved => {}
            },
            ChatWindowMsg::Toast(text) => widgets.toasts.add_toast(text_toast(&text)),
            ChatWindowMsg::Close if self.is_closing || self.chat_id.is_none() => {}
            ChatWindowMsg::Close => {
                self.is_closing = true;
                // The rest takes a moment, which nobody has to watch.
                root.set_visible(false);
                self.dismiss_delete_toast();
                self.page.emit(ChatPageMsg::Leave);
                let _ = sender.output(ChatWindowOutput::Closing);
            }
            ChatWindowMsg::Drop => {
                self.is_closing = false;
                self.chat_id = None;
                root.set_visible(false);
                self.dismiss_delete_toast();
                self.page.emit(ChatPageMsg::Reset);
            }
        }
        self.update_title();
        self.update_view(widgets, sender);
    }
}

impl ChatWindow {
    fn update_title(&mut self) {
        let store = self.store.borrow();
        if let Some(chat) = self.chat_id.and_then(|id| store.chats.get(&id)) {
            self.title = store.display_title(chat);
        }
    }

    fn dismiss_delete_toast(&mut self) {
        if let Some(toast) = self.delete_toast.take() {
            toast.dismiss();
        }
    }
}

/// Those of the window's actions that a chat has a use for, with the same shortcuts.
fn add_actions(
    window: &adw::ApplicationWindow,
    chat: &relm4::Sender<ChatPageMsg>,
    sender: &ComponentSender<ChatWindow>,
) {
    for name in ["search-messages", "record", "back", "attach-files"] {
        let action = gio::SimpleAction::new(name, None);
        let (chat, weak) = (chat.clone(), window.downgrade());
        action.connect_activate(move |_, _| {
            // A dialog keeps the keys of the window behind it from working.
            if weak
                .upgrade()
                .is_some_and(|it| it.visible_dialog().is_none())
            {
                chat.emit(match name {
                    "search-messages" => ChatPageMsg::Search,
                    "record" => ChatPageMsg::Record,
                    "back" => ChatPageMsg::Back,
                    _ => ChatPageMsg::AttachFiles,
                });
            }
        });
        window.add_action(&action);
    }

    for &name in MAIN_ACTIONS {
        let action = gio::SimpleAction::new(name, None);
        let output = sender.output_sender().clone();
        action.connect_activate(move |_, _| output.emit(ChatWindowOutput::Main(name)));
        window.add_action(&action);
    }

    let close = gio::SimpleAction::new("close-chat", None);
    let input = sender.input_sender().clone();
    close.connect_activate(move |_, _| input.emit(ChatWindowMsg::Close));
    window.add_action(&close);
    let chat = chat.clone();
    let page = chat.clone();
    super::add_escape(window, move || page.emit(ChatPageMsg::Escape));

    let page = chat.clone();
    window.add_action(&links::telegram_action(move |uri| {
        page.emit(ChatPageMsg::Link(uri));
    }));
    let output = sender.output_sender().clone();
    window.add_action(&links::tag_action(move |tag, chat_id| {
        output.emit(ChatWindowOutput::SearchTag(tag, chat_id));
    }));
    let output = sender.output_sender().clone();
    window.add_action(&viewer::show_message_action(move |chat_id, message_id| {
        output.emit(ChatWindowOutput::OpenMessage {
            chat_id,
            message_id,
        });
    }));
}
