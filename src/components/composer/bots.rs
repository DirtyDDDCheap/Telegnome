//! The composer's side of bots: the Start button, the keyboard of answers, and the list that
//! finishes commands and mentions.

use std::time::Duration;

use tdlib_rs::enums::KeyboardButtonType;
use tdlib_rs::types::{
    Contact, InputMessageContact, InputMessageReplyToMessage, InputMessageText, KeyboardButton,
    User,
};

use super::suggestions::Kind;
use super::*;
use crate::features::bot::inline_query;
use crate::features::bot::press::unsupported;
use crate::features::bot::reply_keyboard::Request;

/// Shorter ones are faces like ":D".
const MIN_EMOJI_QUERY: usize = 2;
/// Typing a name asks the server once, not for every letter.
const SEARCH_DELAY: Duration = Duration::from_millis(200);

impl Composer {
    pub(super) fn gate(&self) -> Option<Gate> {
        let store = self.store.borrow();
        let chat = store.chats.get(&self.chat_id?)?;
        Gate::of(&store, chat).or(self.start_parameter.as_ref().map(|_| Gate::Start))
    }

    pub(super) fn takes_messages(&self) -> bool {
        self.can_join().is_none() && !self.is_read_only() && self.gate().is_none()
    }

    pub(super) fn pass_gate(&mut self, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(gate)) = (self.chat_id, self.gate()) else {
            return;
        };
        let parameter = self.start_parameter.take().unwrap_or_default();
        sender.oneshot_command(async move {
            match gate.pass(chat_id, parameter).await {
                Ok(()) => ComposerCmd::Done,
                Err(error) => ComposerCmd::Failed(error.to_string()),
            }
        });
    }

    /// Follows the message whose keyboard the chat shows.
    pub(super) fn check_markup(&mut self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self
            .chat_id
            .filter(|_| self.thread.is_none() && !self.is_schedule)
        else {
            return;
        };
        let message_id = {
            let store = self.store.borrow();
            let chat = store.chats.get(&chat_id);
            chat.map_or(0, |chat| chat.reply_markup_message_id)
        };
        if self.markup_id == message_id {
            return;
        }
        self.markup_id = message_id;
        if message_id == 0 {
            self.keyboard = None;
            return;
        }
        sender.oneshot_command(async move {
            ComposerCmd::Markup {
                chat_id,
                message_id,
                request: reply_keyboard::load(chat_id, message_id).await,
            }
        });
    }

    pub(super) fn show_request(
        &mut self,
        request: Option<Request>,
        sender: &ComponentSender<Self>,
    ) {
        self.keyboard = None;
        match request {
            Some(Request::Keyboard(keyboard)) => {
                let input = sender.input_sender().clone();
                self.keyboard_view.show(&keyboard, move |button| {
                    input.emit(ComposerMsg::PressKey(Box::new(button)));
                });
                self.keyboard = Some(keyboard);
            }
            Some(Request::Reply(message)) if self.state == ComposerState::Idle => {
                let author = self.store.borrow().full_author(&message);
                self.set_state(Event::Reply(compose_target(ReplyTarget {
                    message_id: message.id,
                    author,
                    text: MessageBody::of(&message.content).formatted().cloned(),
                    summary: message_body::text_of(&message),
                    image: media::media_of(&message.content).and_then(Media::into_preview),
                    quote: None,
                    from_chat_id: None,
                })));
                self.asked_reply = Some(message.id);
            }
            Some(Request::Reply(_)) | None => {}
        }
    }

    /// Once the user has replied, or doesn't want to.
    pub(super) fn finish_asked_reply(&mut self) {
        let replies_to = match &self.state {
            ComposerState::Reply(target) => Some(target.message_id),
            _ => None,
        };
        if self.asked_reply.is_some() && self.asked_reply != replies_to {
            let message_id = self.asked_reply.take();
            if let (Some(chat_id), Some(message_id)) = (self.chat_id, message_id) {
                tdlib::fire(reply_keyboard::finish(chat_id, message_id));
            }
        }
    }

    pub(super) fn shows_keyboard(&self) -> bool {
        let keyboard = self.keyboard.as_ref();
        self.takes_messages()
            && self.recorder.is_none()
            && keyboard.is_some_and(|k| !self.closed_keyboards.contains(&k.message_id))
    }

    pub(super) fn placeholder(&self) -> String {
        if self.is_schedule {
            return gettext("Schedule a message");
        }
        self.keyboard
            .as_ref()
            .map(|keyboard| keyboard.placeholder.clone())
            .filter(|placeholder| !placeholder.is_empty())
            .unwrap_or_else(|| {
                if self.is_anonymous() {
                    gettext("Send anonymously")
                } else {
                    gettext("Message")
                }
            })
    }

    pub(super) fn press_key(
        &mut self,
        button: KeyboardButton,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        match button.r#type {
            KeyboardButtonType::Text => {
                let text = FormattedText {
                    text: button.text,
                    entities: Vec::new(),
                };
                // Only in a group a bot needs to be told that it is meant.
                let is_private = self.chat_is(|_, chat| store::is_private(chat));
                self.answer(text_content(text, None), !is_private, sender);
            }
            KeyboardButtonType::RequestPhoneNumber => {
                let name = self.chat_title();
                let body = gettext(
                    "{name} will know your phone number. This can be useful for integration with other services.",
                );
                let dialog = adw::AlertDialog::new(
                    Some(&gettext("Share Your Phone Number?")),
                    Some(&body.replace("{name}", &name)),
                );
                let (cancel, share) = (gettext("_Cancel"), gettext("_Share"));
                dialog.add_responses(&[("cancel", &cancel), ("share", &share)]);
                dialog.set_response_appearance("share", adw::ResponseAppearance::Suggested);
                dialog.set_close_response("cancel");
                let input = sender.input_sender().clone();
                dialog.connect_response(Some("share"), move |_, _| {
                    input.emit(ComposerMsg::SharePhoneNumber);
                });
                dialog.present(Some(root));
            }
            KeyboardButtonType::RequestPoll(_) => sender.input(ComposerMsg::Poll),
            _ => {
                let _ = sender.output(ComposerOutput::Toast(unsupported()));
            }
        }
    }

    fn chat_title(&self) -> String {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        chat.map(|chat| store.display_title(chat))
            .unwrap_or_default()
    }

    pub(super) fn share_phone_number(&mut self, sender: &ComponentSender<Self>) {
        let own = {
            let store = self.store.borrow();
            store.my_user().map(contact_of)
        };
        if let Some(contact) = own {
            let content = InputMessageContent::InputMessageContact(InputMessageContact { contact });
            self.answer(content, true, sender);
        }
    }

    /// Sends what a key of the bot's keyboard stands for.
    fn answer(
        &mut self,
        content: InputMessageContent,
        is_reply: bool,
        sender: &ComponentSender<Self>,
    ) {
        let (Some(chat_id), Some(keyboard)) = (self.chat_id, &self.keyboard) else {
            return;
        };
        let message_id = keyboard.message_id;
        let is_one_time = keyboard.is_one_time;
        let reply = is_reply.then(|| {
            InputMessageReplyTo::Message(InputMessageReplyToMessage {
                message_id,
                ..Default::default()
            })
        });
        if is_one_time {
            self.keyboard = None;
        }
        run(sender, async move {
            let id = tdlib::client_id();
            functions::send_message(chat_id, None, reply, None, content, id).await?;
            if is_one_time {
                functions::delete_chat_reply_markup(chat_id, message_id, id).await?;
            }
            Ok(())
        });
    }

    fn load_commands_of(&self) -> Option<(i64, ChatType)> {
        let store = self.store.borrow();
        let chat = store.chats.get(&self.chat_id?)?;
        Some((chat.id, chat.r#type.clone()))
    }

    pub(super) fn load_commands(&self, sender: &ComponentSender<Self>) {
        if let Some((chat_id, chat_type)) = self.load_commands_of() {
            sender.oneshot_command(async move {
                ComposerCmd::Commands {
                    chat_id,
                    commands: commands::load(chat_type).await,
                }
            });
        }
    }

    pub(super) fn has_command_menu(&self) -> bool {
        self.commands.as_ref().is_some_and(|all| !all.is_empty())
            && self.chat_is(|store, chat| bot::is_bot(store, chat.id))
    }

    pub(super) fn toggle_commands(&mut self) {
        if self.suggestions.as_ref().is_some_and(Suggestions::is_open) {
            self.suggest(&[]);
        } else {
            let commands = self.commands.as_deref().unwrap_or_default();
            self.suggest(&suggestions::matching(commands, ""));
        }
    }

    pub(super) fn suggest(&self, found: &[Suggestion]) {
        if let Some(suggestions) = &self.suggestions {
            suggestions.show(found);
        }
    }

    fn word(&self) -> Option<Word> {
        let buffer = &self.text.buffer;
        let cursor = buffer.iter_at_offset(buffer.cursor_position());
        Word::at_end_of(&buffer.text(&buffer.start_iter(), &cursor, true))
    }

    /// Offers what can finish the word that is being typed.
    pub(super) fn check_word(&mut self, sender: &ComponentSender<Self>) {
        self.word_generation += 1;
        if self.check_inline(sender) {
            self.suggest(&[]);
            return;
        }
        match self.word() {
            Some(word) if word.kind == Kind::Command && self.may_have_commands() => {
                match &self.commands {
                    Some(commands) => self.suggest(&suggestions::matching(commands, &word.query)),
                    None => self.load_commands(sender),
                }
            }
            Some(word) if self.has_search(&word) => {
                let (input, generation) = (sender.input_sender().clone(), self.word_generation);
                glib::timeout_add_local_once(SEARCH_DELAY, move || {
                    input.emit(ComposerMsg::FindWord(generation));
                });
            }
            _ => self.suggest(&[]),
        }
    }

    fn has_search(&self, word: &Word) -> bool {
        match word.kind {
            Kind::Command => false,
            Kind::Person => word.start == 0 || self.chat_is(is_group),
            Kind::Hashtag => true,
            Kind::Emoji => {
                word.query.chars().count() >= MIN_EMOJI_QUERY && preferences::load().suggests_emoji
            }
        }
    }

    fn may_have_commands(&self) -> bool {
        !self.state.is_editing()
            && self.chat_is(|store, chat| is_group(store, chat) || bot::is_bot(store, chat.id))
    }

    pub(super) fn find_word(&self, generation: u64, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(word)) = (self.chat_id, self.word()) else {
            return;
        };
        if self.word_generation != generation {
            return;
        }
        let topic = self.topic();
        let is_group = self.chat_is(is_group);
        let is_editing = self.state.is_editing();
        sender.oneshot_command(async move {
            let found = match word.kind {
                Kind::Emoji => suggestions::search_emoji(word.query).await,
                Kind::Hashtag => suggestions::search_hashtags(word.query).await,
                Kind::Command | Kind::Person => {
                    // A message for a bot begins with its name.
                    let bots = if word.start == 0 && !is_editing {
                        suggestions::users_of(inline_query::offered(&word.query).await).await
                    } else {
                        Vec::new()
                    };
                    let members = if is_group {
                        suggestions::search_people(chat_id, word.query.clone(), topic).await
                    } else {
                        Vec::new()
                    };
                    return ComposerCmd::People {
                        generation,
                        query: word.query,
                        bots,
                        members,
                    };
                }
            };
            ComposerCmd::Suggested { generation, found }
        });
    }

    pub(super) fn accept(
        &mut self,
        picked: Suggestion,
        how: Accept,
        sender: &ComponentSender<Self>,
    ) {
        match picked {
            Suggestion::Command(command) if how == Accept::Use => {
                self.text.clear();
                self.send_content(text_content(plain(command.text), None), sender);
            }
            Suggestion::Command(command) => {
                self.finish_word(&FormattedText {
                    text: format!("{} ", command.text),
                    entities: Vec::new(),
                });
            }
            Suggestion::Person(person) => self.finish_word(&person.mention()),
            Suggestion::Emoji { emoji, .. } => self.finish_word(&plain(emoji)),
            Suggestion::Hashtag(tag) => self.finish_word(&plain(format!("#{tag} "))),
        }
    }

    /// What is typed in the message box stays there.
    pub(super) fn send_command(&mut self, command: String, sender: &ComponentSender<Self>) {
        if self.can_write && self.takes_messages() {
            let command = InputMessageContent::InputMessageText(InputMessageText {
                text: plain(command),
                link_preview_options: None,
                clear_draft: false,
            });
            self.send_content(command, sender);
        }
    }

    pub(super) fn mention(&self, id: i64) {
        let store = self.store.borrow();
        let username = |chat| store.usernames(chat)?.active_usernames.first();
        let mention = match store.users.get(&id) {
            Some(user) => suggestions::Person::of(user).mention(),
            None => match store.chats.get(&id).and_then(username) {
                Some(username) => FormattedText {
                    text: format!("@{username} "),
                    entities: Vec::new(),
                },
                None => return,
            },
        };
        drop(store);

        let buffer = &self.text.buffer;
        let mut before = buffer.iter_at_offset(buffer.cursor_position());
        if before.backward_char() && !before.char().is_whitespace() {
            buffer.insert_at_cursor(" ");
        }
        self.text.insert(&mention);
    }

    fn finish_word(&self, text: &FormattedText) {
        let buffer = &self.text.buffer;
        let cursor = buffer.iter_at_offset(buffer.cursor_position());
        let start = self.word().map_or(cursor.offset(), |word| word.start);
        buffer.select_range(&buffer.iter_at_offset(start), &cursor);
        self.text.insert(text);
    }
}

fn plain(text: String) -> FormattedText {
    FormattedText {
        text,
        entities: Vec::new(),
    }
}

fn is_group(_: &Store, chat: &Chat) -> bool {
    !store::is_private(chat) && !permissions::is_channel(chat)
}

fn contact_of(user: &User) -> Contact {
    Contact {
        phone_number: user.phone_number.clone(),
        first_name: user.first_name.clone(),
        last_name: user.last_name.clone(),
        user_id: user.id,
        ..Default::default()
    }
}
