//! Asks a bot while a message like "@gif cats" is written, and sends the answer the user picks.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::inline_results::{self, InlineResults};
use super::*;
use crate::features::bot::inline_query::{self, Asked, Bot, Page};
use crate::features::bot::location_access;
use crate::libs::geolocation::Locator;

const ASK_DELAY: Duration = Duration::from_millis(400);
/// How long a position is good for.
const LOCATION_AGE: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct InlineBots {
    results: Option<InlineResults>,
    /// The bots by their usernames, `None` for a name that is of something else.
    known: HashMap<String, Option<Bot>>,
    asked: Option<Asked>,
    query_id: i64,
    /// Where the next page begins, empty after the last.
    next: String,
    /// Counts the questions, so late answers don't open.
    generation: u64,
    /// Where the user was, `None` when that can't be found out.
    position: Option<(Instant, Option<Location>)>,
    /// Runs until the first answer.
    locator: Option<Locator>,
    /// A question whether a bot may know the location is open.
    is_asking: bool,
    /// The user put off the question of these bots.
    put_off: HashSet<i64>,
}

#[derive(Debug)]
pub struct Answer {
    generation: u64,
    username: String,
    /// `None` while Telegram has not told.
    bot: Option<Option<Bot>>,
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

    pub(super) fn ask_bot(
        &mut self,
        generation: u64,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        if generation == self.inline.generation && !self.waits_for_location(root, sender) {
            self.ask_from(String::new(), sender);
        }
    }

    fn asked_bot(&self) -> Option<&Bot> {
        let asked = self.inline.asked.as_ref()?;
        self.inline.known.get(&asked.username)?.as_ref()
    }

    /// The bot is asked later, by `may_locate` or `located`.
    fn waits_for_location(
        &mut self,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) -> bool {
        let Some(bot) = self.asked_bot().filter(|bot| bot.needs_location).cloned() else {
            return false;
        };
        let input = sender.input_sender().clone();
        match location_access::of(bot.id) {
            Some(false) => false,
            Some(true) => {
                let is_fresh = |(at, _): &(Instant, _)| at.elapsed() < LOCATION_AGE;
                if self.inline.position.as_ref().is_some_and(is_fresh) {
                    return false;
                }
                if self.inline.locator.is_none() {
                    let locator =
                        Locator::start(move |place| input.emit(ComposerMsg::Located(place)));
                    self.inline.locator = Some(locator);
                }
                true
            }
            None if self.inline.put_off.contains(&bot.id) => false,
            None => {
                if !std::mem::replace(&mut self.inline.is_asking, true) {
                    location_access::ask(root, bot.id, &bot.name, move |is_allowed| {
                        input.emit(ComposerMsg::MayLocate(is_allowed));
                    });
                }
                true
            }
        }
    }

    pub(super) fn may_locate(
        &mut self,
        is_allowed: bool,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        self.inline.is_asking = false;
        if let Some(id) = self.asked_bot().map(|bot| bot.id).filter(|_| !is_allowed) {
            self.inline.put_off.insert(id);
        }
        self.ask_bot(self.inline.generation, root, sender);
    }

    pub(super) fn located(&mut self, place: Option<Location>, sender: &ComponentSender<Self>) {
        self.inline.locator = None;
        self.inline.position = Some((Instant::now(), place));
        if self.asked_bot().is_some_and(|bot| bot.needs_location) {
            self.ask_from(String::new(), sender);
        }
    }

    /// Only for a bot that may know.
    fn location_for(&self, bot: &Bot) -> Option<Location> {
        let is_allowed = bot.needs_location && location_access::of(bot.id) == Some(true);
        let (_, place) = self.inline.position.as_ref().filter(|_| is_allowed)?;
        place.clone()
    }

    fn ask_from(&self, offset: String, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(asked)) = (self.chat_id, self.inline.asked.clone()) else {
            return;
        };
        let known = self.asked_bot().cloned();
        let location = known.as_ref().and_then(|bot| self.location_for(bot));
        let generation = self.inline.generation;
        sender.oneshot_command(async move {
            // A failure is not worth a notice: the user may still be typing.
            let log = |error| glib::g_warning!("ggram", "Asking a bot failed: {error}");
            let is_known = known.is_some();
            let bot = match known {
                Some(bot) => Some(Some(bot)),
                None => inline_query::find(asked.username.clone())
                    .await
                    .map_err(log)
                    .ok(),
            };
            let is_first = offset.is_empty();
            let page = match bot.clone().flatten() {
                // The user has a say first.
                Some(bot) if bot.needs_location && !is_known => None,
                Some(bot) => inline_query::ask(bot.id, chat_id, location, asked.query, offset)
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

    pub(super) fn show_answer(
        &mut self,
        answer: Answer,
        root: &impl IsA<gtk::Widget>,
        sender: &ComponentSender<Self>,
    ) {
        let is_other = answer.bot == Some(None);
        let is_new = answer.bot.is_some() && !self.inline.known.contains_key(&answer.username);
        if let Some(bot) = answer.bot {
            self.inline.known.insert(answer.username, bot);
        }
        if answer.generation != self.inline.generation {
            return;
        }
        if is_other {
            self.inline.close();
            return;
        }
        if is_new && self.asked_bot().is_some_and(|bot| bot.needs_location) {
            self.ask_bot(answer.generation, root, sender);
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
                if let Some(chat_id) = self.asked_bot().map(|bot| bot.id) {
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
