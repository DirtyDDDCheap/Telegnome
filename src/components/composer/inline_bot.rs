//! Asks a bot while a message like "@gif cats" is written, and sends the answer the user picks.

use std::collections::HashMap;
use std::time::Duration;

use super::inline_results::{self, InlineResults};
use super::*;
use crate::features::bot::inline_query::{self, Asked, Page};

const ASK_DELAY: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct InlineBots {
    results: Option<InlineResults>,
    /// The bots by their usernames, `None` for a name that is of something else.
    known: HashMap<String, Option<i64>>,
    asked: Option<Asked>,
    query_id: i64,
    /// Where the next page begins, empty after the last.
    next: String,
    /// Counts the questions, so late answers don't open.
    generation: u64,
}

#[derive(Debug)]
pub struct Answer {
    generation: u64,
    username: String,
    /// `None` while Telegram has not told.
    bot: Option<Option<i64>>,
    is_first: bool,
    page: Option<Page>,
}

impl InlineBots {
    pub fn install(
        &mut self,
        field: &impl IsA<gtk::Widget>,
        view: &gtk::TextView,
        input: relm4::Sender<ComposerMsg>,
    ) {
        let results = InlineResults::new(field, view, move |event| {
            input.emit(ComposerMsg::Inline(event));
        });
        self.results = Some(results);
    }

    pub fn close(&mut self) {
        self.generation += 1;
        self.asked = None;
        if let Some(results) = &self.results {
            results.hide();
        }
    }
}

impl Composer {
    /// Whether the text is for a bot, as far as is known.
    pub(super) fn check_inline(&mut self, sender: &ComponentSender<Self>) -> bool {
        let can_ask = !self.state.is_editing() && self.state.forward().is_none();
        let buffer = &self.text.buffer;
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        let asked = Asked::of(&text)
            .filter(|asked| can_ask && self.inline.known.get(&asked.username) != Some(&None));
        if asked == self.inline.asked {
            return asked.is_some();
        }
        let Some(asked) = asked else {
            self.inline.close();
            return false;
        };
        self.inline.generation += 1;
        self.inline.asked = Some(asked);
        let (input, generation) = (sender.input_sender().clone(), self.inline.generation);
        glib::timeout_add_local_once(ASK_DELAY, move || {
            input.emit(ComposerMsg::AskBot(generation));
        });
        true
    }

    pub(super) fn ask_bot(&self, generation: u64, sender: &ComponentSender<Self>) {
        if generation == self.inline.generation {
            self.ask_from(String::new(), sender);
        }
    }

    fn ask_from(&self, offset: String, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(asked)) = (self.chat_id, self.inline.asked.clone()) else {
            return;
        };
        let known = self.inline.known.get(&asked.username).copied().flatten();
        let generation = self.inline.generation;
        sender.oneshot_command(async move {
            // A failure is not worth a notice: the user may still be typing.
            let log = |error| glib::g_warning!("ggram", "Asking a bot failed: {error}");
            let bot = match known {
                Some(bot) => Some(Some(bot)),
                None => inline_query::find(asked.username.clone())
                    .await
                    .map_err(log)
                    .ok(),
            };
            let is_first = offset.is_empty();
            let page = match bot.flatten() {
                Some(bot) => inline_query::ask(bot, chat_id, asked.query, offset)
                    .await
                    .map_err(log)
                    .ok(),
                None => None,
            };
            ComposerCmd::Answered(Box::new(Answer {
                generation,
                username: asked.username,
                bot,
                is_first,
                page,
            }))
        });
    }

    pub(super) fn show_answer(&mut self, answer: Answer) {
        if let Some(bot) = answer.bot {
            self.inline.known.insert(answer.username, bot);
        }
        if answer.generation != self.inline.generation {
            return;
        }
        if answer.bot == Some(None) {
            self.inline.close();
            return;
        }
        let Some(results) = &self.inline.results else {
            return;
        };
        match answer.page {
            Some(page) => {
                results.show(&page, answer.is_first);
                self.inline.query_id = page.query_id;
                self.inline.next = page.next;
            }
            None if answer.is_first => results.hide(),
            None => {}
        }
    }

    pub(super) fn on_inline(
        &mut self,
        event: inline_results::Event,
        sender: &ComponentSender<Self>,
    ) {
        match event {
            inline_results::Event::Pick(id) => self.send_result(id, sender),
            inline_results::Event::NextPage => self.ask_from(self.inline.next.clone(), sender),
            inline_results::Event::Start(parameter) => {
                let asked = self.inline.asked.as_ref();
                let bot = asked.and_then(|asked| self.inline.known.get(&asked.username).copied());
                if let Some(chat_id) = bot.flatten() {
                    let _ = sender.output(ComposerOutput::StartBot { chat_id, parameter });
                }
            }
        }
    }

    fn send_result(&mut self, result_id: String, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let query_id = self.inline.query_id;
        self.inline.close();
        self.text.clear();
        self.typing.cancel(chat_id);
        let reply = self.state.reply_to();
        self.set_state(Event::Sent);
        let (topic, options) = (self.topic(), self.take_options());
        run(sender, async move {
            functions::send_inline_query_result_message(
                chat_id,
                topic,
                reply,
                options,
                query_id,
                result_id,
                false,
                tdlib::client_id(),
            )
            .await
            .map(drop)
        });
    }

    /// Puts a text in place of what is written, as if the user had typed it.
    pub(super) fn write(&mut self, text: &str, sender: &ComponentSender<Self>) {
        self.text.clear();
        self.text.buffer.insert_at_cursor(text);
        sender.input(ComposerMsg::Focus);
    }
}
