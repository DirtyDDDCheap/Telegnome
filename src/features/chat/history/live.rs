use std::cell::RefCell;
use std::ops::Range;
use std::time::Instant;

use tdlib_rs::enums::{ChatMemberStatus, ChatType, MessageContent};
use tdlib_rs::types::{Chat, MessageInteractionInfo, MessageReplyToMessage, UpdateMessageEdited};

use super::attention::LAYOUT_TIME;
use super::jump::visible_rows;
use super::paging::{group_rows, splice_rows};
use super::*;
use crate::features::schedule;
use crate::modules::markup;
use crate::modules::message_body::{self, MessageBody, Receipt};
use crate::modules::notice;
use crate::modules::permissions::is_channel;
use crate::modules::store::Store;

/// The message that another one replies to or pins.
fn request_replied(message: &Message, sender: &ComponentSender<MessageHistory>) {
    let (chat_id, message_id) = (message.chat_id, message.id);
    sender.oneshot_command(async move {
        match functions::get_replied_message(chat_id, message_id, tdlib::client_id()).await {
            Ok(enums::Message::Message(replied)) => HistoryCmd::ReplyLoaded {
                chat_id,
                message_id,
                replied: Box::new(replied),
            },
            Err(_) => HistoryCmd::Done,
        }
    });
}

impl MessageHistory {
    pub(super) fn apply(&mut self, update: Update, sender: &ComponentSender<Self>) {
        self.apply_to_cache(&update);
        match update {
            Update::NewMessage(u) => self.append_message(&u.message, sender),
            Update::MessageSendSucceeded(u) => {
                self.replace_message(u.old_message_id, &u.message, sender)
            }
            Update::MessageSendFailed(u) if self.chat_id == Some(u.message.chat_id) => {
                self.replace_message(u.old_message_id, &u.message, sender)
            }
            Update::MessageContent(u) if self.chat_id == Some(u.chat_id) => {
                self.update_row(u.message_id, |row| row.set_content(&u.new_content));
                self.look_soon(sender);
            }
            Update::MessageEdited(u) if self.chat_id == Some(u.chat_id) => {
                self.update_row(u.message_id, |row| edit_row(row, &u));
            }
            Update::DeleteMessages(u) if u.is_permanent && self.chat_id == Some(u.chat_id) => {
                u.message_ids.iter().for_each(|&id| self.remove_message(id));
                let _ = sender.output(HistoryOutput::PinnedDeleted(u.message_ids));
            }
            Update::MessageIsPinned(u) if self.chat_id == Some(u.chat_id) => {
                self.update_row(u.message_id, |row| row.is_pinned = u.is_pinned);
                let _ = sender.output(HistoryOutput::PinChanged);
            }
            Update::MessageUnreadReactions(u) if self.chat_id == Some(u.chat_id) => {
                let is_waiting = !u.unread_reactions.is_empty();
                self.set_waiting(Attention::Reaction, u.message_id, is_waiting, sender);
            }
            Update::MessageMentionRead(u) if self.chat_id == Some(u.chat_id) => {
                self.set_waiting(Attention::Mention, u.message_id, false, sender);
            }
            Update::MessageInteractionInfo(u) if self.chat_id == Some(u.chat_id) => {
                let reactions = self.reactions_of(u.chat_id, u.interaction_info.as_ref());
                let stats = self.stats_of(u.chat_id, u.interaction_info.as_ref());
                if self.set_stats(u.message_id, stats) {
                    self.redraw_row(u.message_id);
                }
                // Channels report every new view this way: no reason to rebuild the row.
                let is_changed = self
                    .find_row(u.message_id)
                    .is_some_and(|(_, row)| row.reactions != reactions);
                if is_changed {
                    self.update_row(u.message_id, |row| row.reactions = reactions);
                }
            }
            _ => {}
        }
    }

    pub(super) fn append_message(&mut self, message: &Message, sender: &ComponentSender<Self>) {
        if !self.is_shown_here(message) {
            return;
        }
        if self.is_schedule {
            self.insert_scheduled(message, sender);
            return;
        }
        self.newest_comment_id = self.newest_comment_id.max(message.id);
        if message.contains_unread_mention {
            self.add_waiting(Attention::Mention, vec![message.id], sender);
        }
        // The loaded page ends before the newest messages: appending would leave a gap.
        if self.has_newer {
            if message.is_outgoing {
                self.jump_to_latest(sender);
            } else {
                self.unseen_count += 1;
                self.has_unread = true;
            }
            return;
        }

        let follow = self.follow_new(message);
        let row = self.build_row(message, sender, true, &[]);
        let position = self.messages.len();
        self.messages.insert(position, row);
        self.regroup(position.saturating_sub(1));
        self.regroup(position);
        self.note_new(position, message);
        if !message.is_outgoing || message.sending_state.is_some() {
            self.note_effect(message);
        }
        self.look_soon(sender);

        match follow {
            Follow::Bottom => return self.scroll_to_bottom(),
            Follow::FirstUnread => self.scroll_to_unread(),
            Follow::Nothing => (),
        }
        self.unseen_count += 1;
        // The end moved away from a list that stands still.
        let sender = sender.clone();
        glib::timeout_add_local_once(LAYOUT_TIME, move || sender.input(HistoryMsg::Scrolled));
    }

    /// A sent message gets its server id; it keeps its place and grouping.
    pub(super) fn replace_message(
        &mut self,
        old_id: i64,
        message: &Message,
        sender: &ComponentSender<Self>,
    ) {
        let Some((position, old)) = self.find_row(old_id) else {
            return;
        };

        if let Some(picked) = self.selection.as_mut()
            && picked.remove(&old_id)
        {
            picked.insert(message.id);
            picking::set(self.selection.clone());
        }
        if self.due_effects.remove(&old_id) {
            self.due_effects.insert(message.id);
        }
        let stays_at_bottom = self.stays_at_bottom();
        let row = self.build_row(message, sender, false, &[]);
        self.set_row(
            position,
            MessageRow {
                starts_day: old.starts_day,
                starts_group: old.starts_group,
                ends_group: old.ends_group,
                ..row
            },
        );
        if message.media_album_id != 0 {
            self.regroup(position.saturating_sub(1));
            self.regroup(position);
            self.regroup(position + 1);
        }
        if stays_at_bottom {
            self.scroll_to_bottom();
        }
    }

    pub(super) fn remove_message(&mut self, id: i64) {
        if let Some(picked) = self.selection.as_mut()
            && picked.remove(&id)
        {
            picking::set(self.selection.clone());
        }
        let Some(position) = self.messages.find(|row| row.id == id) else {
            return;
        };

        // The end of the list may still show a part of the newest message, which goes.
        let is_newest = !self.has_newer && position + 1 == self.messages.len();
        let ends_in_view = self.stays_at_bottom()
            || is_newest
                && visible_rows(&self.messages.view)
                    .iter()
                    .any(|&(row, _)| row == id);
        self.messages.remove(position);
        if let Some(previous) = position.checked_sub(1) {
            self.regroup(previous);
        }
        self.regroup(position);
        if ends_in_view {
            self.glide.follow_bottom();
        }
    }

    /// The message leaves the list now; TDLib deletes it when the Undo toast ends.
    pub(super) fn hide_for_delete(
        &mut self,
        message_ids: Vec<i64>,
        for_everyone: bool,
        sender: &ComponentSender<Self>,
    ) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let rows: Vec<MessageRow> = message_ids
            .iter()
            .filter_map(|&id| self.find_row(id))
            .map(|(_, row)| row)
            .collect();
        let Some(first) = rows.first().map(|row| row.id) else {
            return;
        };

        self.finish_delete(sender);
        rows.iter().for_each(|row| self.remove_message(row.id));
        self.pending_delete = Some(PendingDelete {
            chat_id,
            rows,
            for_everyone,
        });
        let _ = sender.output(HistoryOutput::DeletePending(first));
    }

    pub(super) fn undo_delete(&mut self, message_id: i64) {
        if !self.is_pending(message_id) {
            return;
        }
        let Some(PendingDelete { rows, .. }) = self.pending_delete.take() else {
            return;
        };

        for row in rows {
            let position = self
                .messages
                .find(|other| other.id > row.id)
                .unwrap_or(self.messages.len());
            splice_rows(&self.messages, position, 0, vec![row]);
            if let Some(previous) = position.checked_sub(1) {
                self.regroup(previous);
            }
            self.regroup(position);
            self.regroup(position + 1);
        }
    }

    /// A toast that ended without Undo. Toasts of earlier deletions were finished already.
    pub(super) fn finish_delete_of(&mut self, message_id: i64, sender: &ComponentSender<Self>) {
        if self.is_pending(message_id) {
            self.finish_delete(sender);
        }
    }

    pub(super) fn finish_delete(&mut self, sender: &ComponentSender<Self>) {
        let Some(PendingDelete {
            chat_id,
            rows,
            for_everyone,
        }) = self.pending_delete.take()
        else {
            return;
        };

        let ids = rows.iter().map(|row| row.id).collect();
        run(sender, async move {
            functions::delete_messages(chat_id, ids, for_everyone, tdlib::client_id()).await
        });
    }

    /// The Undo toast carries the first message's id.
    fn is_pending(&self, message_id: i64) -> bool {
        self.pending_delete
            .as_ref()
            .and_then(|pending| pending.rows.first())
            .is_some_and(|row| row.id == message_id)
    }

    pub(super) fn set_reply(&mut self, chat_id: i64, message_id: i64, replied: &Message) {
        if self.chat_id != Some(chat_id) {
            return;
        }
        let (author, accent) = {
            let store = self.store.borrow();
            let accent = store.sender_accent(&replied.sender_id);
            (store.full_author(replied), accent)
        };
        let body = MessageBody::of(&replied.content);
        let markup = markup::preview(body.formatted(), &message_body::text_of(replied));
        let places = markup::preview_places(body.formatted());
        let image = media::media_of(&replied.content).and_then(Media::into_preview);
        let store = self.store.clone();
        self.update_row(message_id, |row| {
            if row.is_notice {
                let summary = body.caption_text();
                let summary = summary.unwrap_or_else(|| message_body::text_of(replied));
                row.name_pinned(&store.borrow(), replied.id, &summary);
            }
            if let Some(reply) = &mut row.reply {
                reply.author = author;
                reply.accent = Some(accent);
                reply.sender = Some(replied.sender_id.clone());
                reply.image = image;
                if reply.quote.is_none() {
                    reply.markup = markup;
                    reply.places = places;
                }
            }
        });
    }

    /// `pending` holds rows of a page that are built but not inserted yet.
    pub(super) fn build_row(
        &self,
        message: &Message,
        sender: &ComponentSender<Self>,
        is_new: bool,
        pending: &[MessageRow],
    ) -> MessageRow {
        let store = self.store.borrow();
        let chat = store.chats.get(&message.chat_id);
        let reply = match &message.reply_to {
            Some(MessageReplyTo::Message(r)) if !self.answers_post(r) => {
                Some(self.reply_shown(message, r, sender, pending))
            }
            _ => None,
        };
        // The user may write as a channel: only the name tells it.
        let is_plain_own =
            message.is_outgoing && matches!(message.sender_id, MessageSender::User(_));
        let shows_author = chat.is_some_and(store::is_group) && !is_plain_own;
        let photo = store.sender_photo(&message.sender_id).cloned();
        let scheduled = message.scheduling_state.clone();
        let (date_unix, day, time) = match &scheduled {
            Some(state) => (
                schedule::send_date(state),
                schedule::day_label(state),
                schedule::time_label(state),
            ),
            None => (
                message.date,
                format::format_day(message.date),
                format::format_time(message.date),
            ),
        };
        let is_sent = scheduled.is_none();
        let receipt = match chat {
            Some(chat) if is_sent || message.sending_state.is_some() => {
                message_body::receipt(chat, message)
            }
            _ => Receipt::None,
        };

        let mut row = MessageRow {
            id: message.id,
            is_outgoing: message.is_outgoing,
            sender_key: message_body::sender_key(&message.sender_id),
            sender: message.sender_id.clone(),
            author: store.full_author(message),
            shows_author,
            reply,
            forwarded_from: message
                .forward_info
                .as_ref()
                // The post is forwarded to the group from its channel, which its author names.
                .filter(|_| !self.is_post(message.id))
                .map(|info| message_body::snippet(&store.origin_name(&info.origin))),
            via_bot: store
                .username_of(message.via_bot_user_id)
                .map(str::to_owned),
            markup: String::new(),
            plain: String::new(),
            summary: String::new(),
            media: None,
            paid: Vec::new(),
            card: None,
            rich: None,
            link: None,
            album_id: message.media_album_id,
            album: None,
            is_hidden: false,
            is_notice: false,
            is_text_above: None,
            big_emoji: None,
            animated_emoji: None,
            formatted: None,
            date_unix,
            day,
            time,
            scheduled,
            effect_id: message.effect_id,
            is_edited: message.edit_date > 0,
            transcript: None,
            is_transcript_open: false,
            is_pinned: message.is_pinned,
            can_pin: is_sent && chat.is_some_and(|chat| store.can_pin(chat)),
            can_reply: is_sent && chat.is_some_and(|chat| !store.is_read_only(chat)),
            can_forward: is_sent && chat.is_some_and(|chat| !chat.has_protected_content),
            has_link: is_sent
                && chat.is_some_and(|chat| matches!(chat.r#type, ChatType::Supergroup(_))),
            offers_statistics: self.offers_statistics.clone(),
            can_report: is_sent
                && !message.is_outgoing
                && chat.is_some_and(|chat| can_report(&store, chat)),
            receipt,
            starts_unread: false,
            starts_day: true,
            starts_group: true,
            ends_group: true,
            photo,
            accent: store.sender_accent(&message.sender_id),
            arrived: is_new.then(Instant::now),
            reactions: self.reactions_of(message.chat_id, message.interaction_info.as_ref()),
            stats: Rc::new(RefCell::new(
                self.stats_of(message.chat_id, message.interaction_info.as_ref()),
            )),
            buttons: inline_keyboard::rows_of(message.reply_markup.as_ref()),
            can_react: is_sent && chat.is_some_and(reactions::allowed_in),
            chat_id: message.chat_id,
            highlight: Rc::default(),
            translation: Rc::default(),
        };
        row.set_content(&message.content);
        if let Some(text) = notice::of(&store, message) {
            row.become_notice(&text);
        }
        if let MessageContent::MessagePinMessage(pin) = &message.content {
            match self.loaded_row(pin.message_id, pending) {
                Some(pinned) => row.name_pinned(&store, pinned.id, &pinned.summary),
                None => request_replied(message, sender),
            }
        }
        row
    }

    fn reactions_of(&self, chat_id: i64, info: Option<&MessageInteractionInfo>) -> Vec<Reaction> {
        reactions::from_info(info, chat_id, &self.store.borrow())
    }

    fn stats_of(&self, chat_id: i64, info: Option<&MessageInteractionInfo>) -> Stats {
        let store = self.store.borrow();
        let is_channel = store.chats.get(&chat_id).is_some_and(is_channel);
        Stats::of(info, is_channel, &store)
    }

    fn is_post(&self, message_id: i64) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| thread.is_post(message_id))
    }

    /// Every comment replies to the post: only a quote of it is worth showing.
    fn answers_post(&self, reply: &MessageReplyToMessage) -> bool {
        self.is_post(reply.message_id) && reply.quote.as_ref().is_none_or(|quote| !quote.is_manual)
    }

    fn loaded_row(&self, message_id: i64, pending: &[MessageRow]) -> Option<MessageRow> {
        let is_it = |row: &&MessageRow| row.id == message_id;
        let waiting = pending.iter().find(is_it).cloned();
        waiting.or_else(|| self.find_row(message_id).map(|(_, row)| row))
    }

    /// The quoted message from the loaded rows, or a placeholder while TDLib fetches it.
    pub(super) fn find_reply(
        &self,
        message: &Message,
        replied_id: i64,
        sender: &ComponentSender<Self>,
        pending: &[MessageRow],
    ) -> Reply {
        if let Some(row) = self.loaded_row(replied_id, pending) {
            return Reply {
                chat_id: row.chat_id,
                message_id: replied_id,
                author: self.full_name(&row),
                accent: Some(row.accent),
                sender: Some(row.sender),
                markup: markup::preview(row.formatted.as_ref(), &row.summary),
                places: markup::preview_places(row.formatted.as_ref()),
                quote: None,
                image: row.media.and_then(Media::into_preview),
            };
        }

        request_replied(message, sender);
        Reply {
            chat_id: message.chat_id,
            message_id: replied_id,
            author: String::new(),
            sender: None,
            accent: None,
            markup: gettext("Message"),
            places: Places::default(),
            quote: None,
            image: None,
        }
    }

    pub(super) fn row_at(&self, position: u32) -> Option<MessageRow> {
        // GListStore may answer with its last item for the position after it (gliststore.c
        // steps back from the end it remembers).
        if position >= self.messages.len() {
            return None;
        }
        self.messages
            .get(position)
            .map(|item| item.borrow().clone())
    }

    pub(super) fn find_row(&self, id: i64) -> Option<(u32, MessageRow)> {
        let position = self.messages.find(|row| row.id == id)?;
        Some((position, self.row_at(position)?))
    }

    pub(super) fn newest_id(&self) -> Option<i64> {
        let last = self.messages.len().checked_sub(1)?;
        self.row_at(last).map(|row| row.id)
    }

    pub(super) fn last_message_id(&self) -> i64 {
        if self.thread.is_some() {
            return self.newest_comment_id;
        }
        let store = self.store.borrow();
        self.chat_id
            .and_then(|id| store.chats.get(&id))
            .and_then(|chat| chat.last_message.as_ref())
            .map_or(0, |message| message.id)
    }

    pub(super) fn update_row(&mut self, id: i64, change: impl FnOnce(&mut MessageRow)) {
        if let Some(row) = self.waiting_rows().find(|row| row.id == id) {
            return change(row);
        }
        let Some((position, mut row)) = self.find_row(id) else {
            return;
        };

        let is_album = row.album_id != 0;
        let stays_at_bottom = self.stays_at_bottom() && !self.glide.is_moving();
        change(&mut row);
        self.set_row(position, row);
        if is_album {
            self.regroup(position);
        }
        // The row may be higher now, with its first reaction for one.
        if stays_at_bottom {
            self.glide.follow_bottom();
        }
    }

    /// Rows are immutable once bound: remove and insert to show a change.
    pub(super) fn set_row(&mut self, position: u32, row: MessageRow) {
        splice_rows(&self.messages, position, 1, vec![row]);
    }

    /// Recomputes the day separator, grouping flags and album from the neighbours.
    pub(super) fn regroup(&mut self, position: u32) {
        let run = self.album_run(position);
        let old: Vec<MessageRow> = run.clone().filter_map(|p| self.row_at(p)).collect();
        let previous = match run.start.checked_sub(1) {
            Some(position) => self.row_at(position),
            None => self.waiting_beside(End::Top).cloned(),
        };
        let next = self
            .row_at(run.end)
            .or_else(|| self.waiting_beside(End::Bottom).cloned());

        let mut rows = old.clone();
        group_rows(&mut rows, previous.as_ref(), next.as_ref());
        if rows
            .iter()
            .zip(&old)
            .any(|(new, old)| !new.is_drawn_as(old))
        {
            splice_rows(&self.messages, run.start, old.len() as u32, rows);
        }
    }

    /// The positions of the album around `position`; only itself for other messages.
    pub(super) fn album_run(&self, position: u32) -> Range<u32> {
        let is_joined = |first: u32| match (self.row_at(first), self.row_at(first + 1)) {
            (Some(row), Some(next)) => album::is_same_album(&row, &next),
            _ => false,
        };
        let (mut start, mut end) = (position, position + 1);
        while start > 0 && is_joined(start - 1) {
            start -= 1;
        }
        while is_joined(end - 1) {
            end += 1;
        }
        start..end
    }

    /// The message with the rest of its album, oldest first.
    pub(super) fn album_rows(&self, message_id: i64) -> Vec<MessageRow> {
        let Some((position, _)) = self.find_row(message_id) else {
            return Vec::new();
        };
        self.album_run(position)
            .filter_map(|position| self.row_at(position))
            .collect()
    }

    pub(super) fn album_ids(&self, message_id: i64) -> Vec<i64> {
        self.album_rows(message_id)
            .iter()
            .map(|row| row.id)
            .collect()
    }

    /// Names, photos and colors of cached rows as the store has them now: users and chats
    /// change while the chat is closed.
    pub(super) fn refresh_senders(&self, rows: &mut [MessageRow]) {
        let store = self.store.borrow();
        for row in rows.iter_mut() {
            let name = store.sender_name(&row.sender);
            if !name.is_empty() {
                row.author = name;
            }
            row.photo = store.sender_photo(&row.sender).cloned();
        }
        drop(store);
        rows.iter_mut().for_each(|row| self.refresh_colors(row));
    }

    fn refresh_colors(&self, row: &mut MessageRow) {
        let store = self.store.borrow();
        row.accent = store.sender_accent(&row.sender);
        if let Some(reply) = &mut row.reply
            && let Some(sender) = &reply.sender
        {
            reply.accent = Some(store.sender_accent(sender));
        }
    }

    /// The rows change where they are: the list makes them anew anyway.
    pub(super) fn refresh_shown_colors(&self) {
        for item in (0..self.messages.len()).filter_map(|position| self.messages.get(position)) {
            self.refresh_colors(&mut item.borrow_mut());
        }
    }

    /// Keeps a closed chat's cached rows current. New messages are left to the network
    /// page that runs when the chat opens again.
    fn apply_to_cache(&mut self, update: &Update) {
        let Some(chat_id) = chat_of(update) else {
            return;
        };
        if self.chat_id == Some(chat_id) && self.thread.is_none() && !self.is_schedule {
            return;
        }
        let (stats, reactions) = match update {
            Update::MessageInteractionInfo(u) => {
                let info = u.interaction_info.as_ref();
                (
                    self.stats_of(chat_id, info),
                    self.reactions_of(chat_id, info),
                )
            }
            _ => Default::default(),
        };
        let Some(rows) = self.cache.rows_mut(chat_id) else {
            return;
        };

        match update {
            Update::MessageContent(u) => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == u.message_id) {
                    row.set_content(&u.new_content);
                }
            }
            Update::MessageEdited(u) => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == u.message_id) {
                    edit_row(row, u);
                }
            }
            Update::MessageIsPinned(u) => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == u.message_id) {
                    row.is_pinned = u.is_pinned;
                }
            }
            Update::MessageInteractionInfo(u) => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == u.message_id) {
                    row.reactions = reactions;
                    row.stats.replace(stats);
                }
            }
            Update::DeleteMessages(u) => rows.retain(|row| !u.message_ids.contains(&row.id)),
            // The sent message comes back with the network page under its new id.
            Update::MessageSendSucceeded(u) => rows.retain(|row| row.id != u.old_message_id),
            Update::MessageSendFailed(u) => {
                if let Some(row) = rows.iter_mut().find(|row| row.id == u.old_message_id) {
                    row.id = u.message.id;
                    row.receipt = Receipt::Failed;
                }
            }
            _ => {}
        }
    }
}

/// A bot may change only the buttons, which doesn't make the message an edited one.
fn edit_row(row: &mut MessageRow, update: &UpdateMessageEdited) {
    row.is_edited = update.edit_date > 0;
    row.buttons = inline_keyboard::rows_of(update.reply_markup.as_ref());
}

/// The chat of an update that changes messages already shown.
pub(super) fn chat_of(update: &Update) -> Option<i64> {
    match update {
        Update::MessageContent(u) => Some(u.chat_id),
        Update::MessageEdited(u) => Some(u.chat_id),
        Update::MessageIsPinned(u) => Some(u.chat_id),
        Update::MessageInteractionInfo(u) => Some(u.chat_id),
        Update::DeleteMessages(u) if u.is_permanent => Some(u.chat_id),
        Update::MessageSendSucceeded(u) => Some(u.message.chat_id),
        Update::MessageSendFailed(u) => Some(u.message.chat_id),
        _ => None,
    }
}

/// Only what others wrote where many read it, or a bot.
fn can_report(store: &Store, chat: &Chat) -> bool {
    match chat.r#type {
        ChatType::Private(_) => bot::is_bot(store, chat.id),
        ChatType::Secret(_) => false,
        _ => !matches!(
            store.member_status(chat),
            Some(ChatMemberStatus::Creator(_))
        ),
    }
}
