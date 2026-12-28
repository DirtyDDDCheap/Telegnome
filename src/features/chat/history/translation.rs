//! Showing a whole chat in another language. Only what is on the screen is translated, a few
//! messages at a time, and Telegram's requests to wait are kept.

use std::time::Instant;

use tdlib_rs::enums::FormattedText as Translated;

use super::jump::visible_rows;
use super::*;
use crate::components::message_bubble::{TEXT_ACTION, id_and_day};
use crate::features::translate::bar::{Action, Offer};
use crate::features::translate::{choice, detect};
use crate::modules::preferences;

/// Fewer messages say little about the language of a chat.
const MIN_ROWS: u32 = 10;
/// More would say no more about it.
const MAX_ROWS: usize = 100;
const MAX_REQUESTS: usize = 3;
/// Translations kept for chats that are opened again.
const MAX_KEPT: usize = 1000;

#[derive(Default)]
pub struct ChatTranslation {
    from: Option<&'static str>,
    to: String,
    /// The languages that the user reads.
    kept: Vec<String>,
    is_on: bool,
    /// How many rows there were when the language was last looked for.
    checked: u32,
    pending: HashSet<i64>,
    /// Not asked for again until the chat is opened anew.
    settled: HashSet<i64>,
    paused_until: Option<Instant>,
    /// What the page was last told.
    announced: Option<Offer>,
    /// By chat, message and language: the original and its translation.
    done: HashMap<(i64, i64, String), (String, FormattedText)>,
}

impl ChatTranslation {
    fn is_showing(&self) -> bool {
        self.announced.as_ref().is_some_and(|offer| offer.is_on)
    }
}

impl MessageHistory {
    pub(super) fn begin_translation(&mut self) {
        let preferences = preferences::load();
        let translation = &mut self.translation;
        translation.from = None;
        translation.checked = 0;
        translation.pending.clear();
        translation.settled.clear();
        translation.to = translate::language_code();
        translation.kept = translate::kept_languages();
        translation.is_on = self
            .chat_id
            .is_some_and(|id| preferences.translated_chats.contains(&id));
    }

    /// Whether a look at the rows could do something for the translation.
    pub(super) fn awaits_translation(&self) -> bool {
        let is_unknown = self.translation.from.is_none()
            && self.messages.len() != self.translation.checked
            && self.is_translatable();
        is_unknown || self.translation.is_showing()
    }

    fn is_translatable(&self) -> bool {
        let store = self.store.borrow();
        let chat = self.chat_id.and_then(|id| store.chats.get(&id));
        !self.is_schedule && chat.is_some_and(|chat| chat.is_translatable)
    }

    pub(super) fn find_language(&mut self) {
        let count = self.messages.len();
        if self.translation.from.is_some()
            || self.arriving.is_some()
            || count < MIN_ROWS
            || count == self.translation.checked
            || !self.is_translatable()
        {
            return;
        }
        self.translation.checked = count;
        let texts: Vec<String> = (0..count)
            .rev()
            .filter_map(|position| self.row_at(position))
            .filter(|row| !row.is_outgoing && row.card.is_none())
            .take(MAX_ROWS)
            .map(|row| row.plain)
            .collect();
        self.translation.from = detect::main_language(texts.iter().map(String::as_str));
    }

    fn offer(&self) -> Option<Offer> {
        let translation = &self.translation;
        let from = translation.from.filter(|_| self.is_translatable())?;
        let is_read = translation
            .kept
            .iter()
            .any(|code| detect::is_same(code, from));
        (!is_read && !detect::is_same(from, &translation.to)).then(|| Offer {
            from,
            to: translation.to.clone(),
            is_on: translation.is_on,
        })
    }

    pub(super) fn announce_translation(&mut self, sender: &ComponentSender<Self>) {
        let offer = self.offer();
        if offer == self.translation.announced {
            return;
        }
        let was_showing = self.translation.is_showing();
        self.translation.announced = offer.clone();
        let _ = sender.output(HistoryOutput::Translation(offer));
        if was_showing {
            self.show_originals();
        }
        self.translate_visible(sender);
    }

    pub(super) fn act_on_translation(
        &mut self,
        action: Action,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        match action {
            Action::Toggle => self.set_translated(!self.translation.is_on),
            Action::ChooseLanguage => {
                let sender = sender.clone();
                choice::pick_target(root, move || sender.input(HistoryMsg::LanguagePicked));
            }
            Action::KeepLanguage => {
                let Some(from) = self.translation.from else {
                    return;
                };
                self.translation.kept.push(from.to_owned());
                let kept = self.translation.kept.clone();
                preferences::update(|preferences| preferences.kept_languages = Some(kept));
            }
            Action::Hide => {
                fire(functions::toggle_chat_is_translatable(
                    chat_id,
                    false,
                    tdlib::client_id(),
                ));
                let text =
                    gettext("Translation bar hidden. You can bring it back in the chat menu.");
                let _ = sender.output(HistoryOutput::Toast(text));
            }
        }
    }

    /// Whoever picks a language wants to see it.
    pub(super) fn change_language(&mut self) {
        self.translation.to = translate::language_code();
        self.translation.pending.clear();
        self.translation.settled.clear();
        self.set_translated(true);
    }

    fn set_translated(&mut self, is_on: bool) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        self.translation.is_on = is_on;
        self.translation.settled.clear();
        preferences::update(|preferences| {
            preferences.translated_chats.retain(|id| *id != chat_id);
            if is_on {
                preferences.translated_chats.push(chat_id);
            }
        });
    }

    /// Shows the translations of the visible messages, and asks for the missing ones.
    pub(super) fn translate_visible(&mut self, sender: &ComponentSender<Self>) {
        if !self.translation.is_showing() || self.transition.is_held() {
            return;
        }
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let to = self.translation.to.clone();
        for (id, _) in visible_rows(&self.messages.view) {
            // In an album only the caption's message has a text.
            let Some(row) = self.captioned(id).filter(|row| !row.is_translated()) else {
                continue;
            };
            let key = (chat_id, row.id, to.clone());
            if let Some((original, text)) = self.translation.done.get(&key)
                && *original == row.plain
            {
                let text = text.clone();
                self.show_translation(&row, text);
                continue;
            }
            if self.needs_translation(&row) {
                self.request_translation(chat_id, &row, sender);
            }
        }
    }

    fn needs_translation(&mut self, row: &MessageRow) -> bool {
        let translation = &mut self.translation;
        if translation.settled.contains(&row.id) || translation.pending.contains(&row.id) {
            return false;
        }
        let language = detect::language_of(&row.plain);
        let is_read = language.is_some_and(|code| detect::is_same(code, &translation.to));
        // One's own messages only when they are clearly in another language.
        let is_own = row.is_outgoing && language.is_none();
        let has_text = row.plain.chars().any(char::is_alphabetic);
        if is_read || is_own || !has_text || row.rich.is_some() || row.card.is_some() {
            translation.settled.insert(row.id);
            return false;
        }
        let is_paused = translation
            .paused_until
            .is_some_and(|until| until > Instant::now());
        !row.is_unsent() && !is_paused && translation.pending.len() < MAX_REQUESTS
    }

    fn request_translation(
        &mut self,
        chat_id: i64,
        row: &MessageRow,
        sender: &ComponentSender<Self>,
    ) {
        self.translation.pending.insert(row.id);
        let (message_id, original) = (row.id, row.plain.clone());
        let to = self.translation.to.clone();
        let client_id = tdlib::client_id();
        sender.oneshot_command(async move {
            let request = functions::translate_message_text(
                chat_id,
                message_id,
                to.clone(),
                String::new(),
                client_id,
            );
            HistoryCmd::Translated {
                key: (chat_id, message_id, to),
                original,
                result: call(request)
                    .await
                    .map(|Translated::FormattedText(text)| text),
            }
        });
    }

    pub(super) fn take_translation(
        &mut self,
        key: (i64, i64, String),
        original: String,
        result: Result<FormattedText, TdError>,
        sender: &ComponentSender<Self>,
    ) {
        let (chat_id, message_id, ref to) = key;
        let is_current = self.chat_id == Some(chat_id) && *to == self.translation.to;
        if is_current {
            self.translation.pending.remove(&message_id);
        }
        match result {
            Ok(text) => {
                if self.translation.done.len() >= MAX_KEPT {
                    self.translation.done.clear();
                }
                self.translation.done.insert(key, (original, text));
            }
            Err(TdError::RateLimited { retry_after_s }) => {
                let wait = Duration::from_secs(u64::from(retry_after_s.max(1)));
                self.translation.paused_until = Some(Instant::now() + wait);
                let sender = sender.clone();
                glib::timeout_add_local_once(wait, move || sender.input(HistoryMsg::Look));
            }
            Err(error) if is_current => {
                // One notice is enough for a chat where nothing works.
                let is_first = !self.translation.settled.contains(&0);
                self.translation.settled.extend([0, message_id]);
                if is_first {
                    let _ = sender.output(HistoryOutput::Toast(error.to_string()));
                }
            }
            Err(_) => {}
        }
        if is_current {
            self.translate_visible(sender);
        }
    }

    fn show_translation(&self, row: &MessageRow, text: FormattedText) {
        let stays_at_bottom = self.stays_at_bottom();
        row.translation.replace(Some(text));
        let shown = self
            .find_row(row.id)
            .and_then(|(position, _)| self.row_at(self.album_run(position).start));
        self.redraw_texts(shown.map(|row| row.id));
        if stays_at_bottom {
            self.glide.follow_bottom();
        }
    }

    fn show_originals(&self) {
        let stays_at_bottom = self.stays_at_bottom();
        for position in 0..self.messages.len() {
            if let Some(row) = self.row_at(position) {
                row.translation.take();
            }
        }
        self.redraw_texts(None);
        if stays_at_bottom {
            self.glide.follow_bottom();
        }
    }

    /// Of one row or of all, also those that wait outside the view.
    pub(super) fn redraw_texts(&self, message_id: Option<i64>) {
        let first = self.messages.view.first_child();
        std::iter::successors(first, |item| item.next_sibling())
            .filter_map(|item| item.first_child())
            .filter(|row| {
                id_and_day(row).is_some_and(|(id, _)| message_id.is_none_or(|it| it == id))
            })
            .for_each(|row| {
                let _ = row.activate_action(TEXT_ACTION, None);
            });
    }
}
