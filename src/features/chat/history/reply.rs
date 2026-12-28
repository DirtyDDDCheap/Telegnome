//! Replies: to a message, an album's picture or a selected part of a text, here or in
//! another chat.

use tdlib_rs::enums::TextEntityType;
use tdlib_rs::types::{InputTextQuote, MessageReplyToMessage};

use super::*;
use crate::components::composer::ReplyTarget;
use crate::components::custom_emoji::Places;
use crate::components::message_bubble::text_selection::{self, Selection};
use crate::features::reactions::Symbol;
use crate::modules::markup;
use crate::modules::message_body::MessageBody;
use crate::modules::preferences::{self, DoubleClick};
use crate::modules::rich_text;

impl MessageHistory {
    /// Where the user can't write, the reply goes to another chat.
    pub(super) fn start_reply(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let can_reply_here = self
            .find_row(message_id)
            .is_none_or(|(_, row)| row.can_reply);
        if !can_reply_here {
            self.ask_reply_elsewhere(message_id, sender);
            return;
        }
        if let Some(target) = self.reply_target(message_id) {
            let _ = sender.output(HistoryOutput::Reply(Box::new(target)));
        }
    }

    /// A double click beside the message.
    pub(super) fn click_beside(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some((_, row)) = self
            .find_row(message_id)
            .filter(|_| self.selection.is_none())
        else {
            return;
        };
        let click = preferences::load().double_click;
        let is_possible = match click {
            DoubleClick::Reply => row.can_reply_somewhere(),
            DoubleClick::Edit => row.can_edit(),
            DoubleClick::Forward => row.can_forward,
            DoubleClick::React => true,
        };
        if !is_possible {
            return;
        }
        text_selection::clear();
        match click {
            DoubleClick::Reply => self.start_reply(message_id, sender),
            DoubleClick::Edit => sender.input(HistoryMsg::Edit(message_id)),
            DoubleClick::Forward => sender.input(HistoryMsg::Forward(message_id)),
            DoubleClick::React => self.quick_react(message_id, sender),
        }
    }

    /// Gives or takes back the user's quick reaction, or the likeliest one that the chat allows.
    fn quick_react(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some((_, row))) = (self.chat_id, self.find_row(message_id)) else {
            return;
        };
        let chosen: Vec<_> = row.reactions.iter().filter(|it| it.is_chosen).collect();
        let quick = self.store.borrow().quick_reaction.clone();
        let quick = quick.as_ref().and_then(Symbol::of);
        let given = chosen.iter().find(|it| Some(&it.symbol) == quick.as_ref());
        if let Some(given) = given.or(chosen.first()) {
            sender.input(HistoryMsg::React(Pick {
                message_id,
                symbol: given.symbol.clone(),
                is_chosen: true,
            }));
            return;
        }
        sender.command(move |out, _| async move {
            if let Some(symbol) = reactions::quick_for(chat_id, message_id, quick).await {
                let _ = out.send(HistoryCmd::React(Pick {
                    message_id,
                    symbol,
                    is_chosen: false,
                }));
            }
        });
    }

    pub(super) fn step_reply(
        &mut self,
        from: Option<i64>,
        is_older: bool,
        sender: &ComponentSender<Self>,
    ) {
        if self.selection.is_some() {
            return;
        }
        let from = from
            .and_then(|id| self.find_row(id))
            .map(|(position, _)| self.album_run(position));
        let count = self.messages.len();
        let candidates: Vec<u32> = match (is_older, from) {
            (true, from) => (0..from.map_or(count, |run| run.start)).rev().collect(),
            (false, Some(run)) => (run.end..count).collect(),
            (false, None) => return,
        };
        let next = candidates
            .into_iter()
            .find(|&position| self.row_at(position).is_some_and(|row| row.can_reply))
            .and_then(|position| self.row_at(self.album_run(position).start));
        if let Some(row) = next {
            text_selection::clear();
            self.start_reply(row.id, sender);
            self.show_message(row.id.into(), sender);
        }
    }

    /// Asks TDLib first: it would send a reply that it doesn't allow as a plain message.
    pub(super) fn ask_reply_elsewhere(&self, message_id: i64, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(target)) = (self.chat_id, self.reply_target(message_id)) else {
            return;
        };
        sender.oneshot_command(async move {
            match forward::can_reply_elsewhere(chat_id, target.message_id).await {
                Ok(()) => HistoryCmd::ReplyElsewhere(Box::new(target)),
                Err(reason) => HistoryCmd::Notice(reason),
            }
        });
    }

    pub(super) fn pick_reply_chat(
        &self,
        target: ReplyTarget,
        root: &gtk::Overlay,
        sender: &ComponentSender<Self>,
    ) {
        let Some(from_chat_id) = self.chat_id else {
            return;
        };
        let sender = sender.clone();
        let title = gettext("Reply In");
        forward::present(root, &self.store.borrow(), &title, move |chat_id| {
            let target = target.clone();
            let _ = sender.output(if chat_id == from_chat_id {
                HistoryOutput::Reply(Box::new(target))
            } else {
                HistoryOutput::ReplyIn {
                    chat_id,
                    target: Box::new(ReplyTarget {
                        from_chat_id: Some(from_chat_id),
                        ..target
                    }),
                }
            });
        });
    }

    /// The selected part of the message's text becomes the quote.
    fn reply_target(&self, message_id: i64) -> Option<ReplyTarget> {
        let (_, mut row) = self.find_row(message_id)?;
        let selection = self.selection_in(message_id);
        if selection.is_some()
            && let Some(captioned) = self.captioned(message_id)
        {
            row = captioned;
        }
        // The server knows only the original's words.
        let quote = selection
            .filter(|_| !row.is_translated())
            .zip(row.formatted.as_ref())
            .and_then(|(selection, text)| quote(text, &selection));
        text_selection::clear();
        Some(ReplyTarget {
            message_id: row.id,
            author: self.full_name(&row),
            image: row.media.and_then(Media::into_preview),
            text: row.formatted,
            summary: row.summary,
            quote,
            from_chat_id: None,
        })
    }

    /// The sender's name, where `author` has "You" for the user's own messages.
    pub(super) fn full_name(&self, row: &MessageRow) -> String {
        let name = self.store.borrow().sender_name(&row.sender);
        if name.is_empty() {
            row.author.clone()
        } else {
            name
        }
    }

    /// The selection in the bubble that shows the message.
    pub(super) fn selection_in(&self, message_id: i64) -> Option<Selection> {
        let selection = text_selection::current()?;
        (selection.message_id == message_id).then_some(selection)
    }

    /// The message whose text the bubble shows: in an album the one with the caption.
    pub(super) fn captioned(&self, message_id: i64) -> Option<MessageRow> {
        self.album_rows(message_id)
            .into_iter()
            .find(|row| !row.plain.is_empty())
    }

    /// The quote above a message, or a placeholder while TDLib fetches the replied message.
    pub(super) fn reply_shown(
        &self,
        message: &Message,
        reply: &MessageReplyToMessage,
        sender: &ComponentSender<Self>,
        pending: &[MessageRow],
    ) -> Reply {
        let quote = reply.quote.clone().filter(|quote| quote.is_manual);
        let quoted = quote
            .as_ref()
            .map(|quote| Some(&quote.text))
            .map(|text| (markup::preview(text, ""), markup::preview_places(text)));
        // Only replies to other chats' messages carry the origin.
        let Some(origin) = &reply.origin else {
            let found = self.find_reply(message, reply.message_id, sender, pending);
            return match quoted {
                Some((markup, places)) => Reply {
                    markup,
                    places,
                    quote,
                    ..found
                },
                None => found,
            };
        };
        let content = reply.content.as_ref().map(|content| {
            let body = MessageBody::of(content);
            let text = body.formatted();
            let markup = markup::preview(text, &body.summary());
            (markup, markup::preview_places(text))
        });
        let (markup, places) = quoted
            .or(content)
            .unwrap_or_else(|| (gettext("Message"), Places::default()));
        let store = self.store.borrow();
        let source = Store::origin_sender(origin);
        Reply {
            chat_id: reply.chat_id,
            message_id: reply.message_id,
            author: store.origin_name(origin),
            accent: source.as_ref().map(|sender| store.sender_accent(sender)),
            sender: source,
            image: reply
                .content
                .as_ref()
                .and_then(media::media_of)
                .and_then(Media::into_preview),
            markup,
            places,
            quote,
        }
    }
}

/// `None` when the selection doesn't match the text.
fn quote(source: &FormattedText, selection: &Selection) -> Option<InputTextQuote> {
    let (mut text, position) = rich_text::part(source, selection.start, &selection.text)?;
    text.entities.retain(|entity| can_be_quoted(&entity.r#type));
    Some(InputTextQuote {
        text,
        rich_texts: Vec::new(),
        position,
    })
}

/// The only entities that Telegram keeps in quotes.
fn can_be_quoted(kind: &TextEntityType) -> bool {
    matches!(
        kind,
        TextEntityType::Bold
            | TextEntityType::Italic
            | TextEntityType::Underline
            | TextEntityType::Strikethrough
            | TextEntityType::Spoiler
            | TextEntityType::CustomEmoji(_)
    )
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::TextEntity;

    use super::*;

    fn entity(offset: i32, length: i32, kind: TextEntityType) -> TextEntity {
        TextEntity {
            offset,
            length,
            r#type: kind,
        }
    }

    fn select(text: &str, start: usize, end: usize) -> Selection {
        Selection {
            message_id: 1,
            start,
            text: text.chars().skip(start).take(end - start).collect(),
            source: FormattedText::default(),
        }
    }

    #[test]
    fn a_quote_counts_utf16_and_keeps_its_formatting() {
        // The emoji is one character and two UTF-16 units.
        let text = "🚉 hello bold world";
        let source = FormattedText {
            text: text.to_owned(),
            entities: vec![
                entity(9, 4, TextEntityType::Bold),
                entity(3, 5, TextEntityType::Url),
            ],
        };
        let quote = quote(&source, &select(text, 7, 12)).unwrap();
        assert_eq!(quote.text.text, "bold");
        assert_eq!(quote.position, 9);
        assert_eq!(quote.text.entities, [entity(0, 4, TextEntityType::Bold)]);
    }

    #[test]
    fn a_selection_of_another_text_is_no_quote() {
        let source = FormattedText {
            text: "one".to_owned(),
            entities: Vec::new(),
        };
        assert!(quote(&source, &select("another text", 2, 6)).is_none());
    }
}
