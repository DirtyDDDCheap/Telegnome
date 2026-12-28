use super::source::{Feed, HistorySource, Part, request_history};
use super::thread::Kind;
use super::*;
use crate::components::glide::NEAR_END;
use crate::components::message_bubble::id_and_day;
use crate::modules::message_body::Receipt;

/// Every alive row is re-measured on a width change, so fewer rows open a chat faster:
/// 50 → 25 took chat switching from 28 to 19 ms p95 (make bench).
pub(super) const PAGE_SIZE: i32 = 25;
/// Screens of history kept loaded ahead of the view, enough for a fast scroll.
const PREFETCH_SCREENS: f64 = 5.0;
/// Keep loading history until the viewport has at least this many messages.
pub(super) const MIN_LOADED: u32 = 20;

impl MessageHistory {
    pub(super) fn open_history(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        let cached = self.cache.take(chat_id);
        let (unread_count, last_read_id) = self
            .store
            .borrow()
            .chats
            .get(&chat_id)
            .map_or((0, 0), |chat| {
                (chat.unread_count, chat.last_read_inbox_message_id)
            });

        if unread_count > 0 && last_read_id != 0 {
            self.open_at_unread(last_read_id, unread_count, sender);
            return;
        }
        if let Some(rows) = cached {
            self.show_cached(chat_id, rows, sender);
            return;
        }
        if HistorySource::current() == HistorySource::Synthetic {
            self.load_older(sender);
            return;
        }

        self.begin_loading(sender);
        self.request_local_page(chat_id, 0, sender);
    }

    /// Rows kept from the last visit, in one splice; the network page merges what is new.
    fn show_cached(
        &mut self,
        chat_id: i64,
        mut rows: Vec<MessageRow>,
        sender: &ComponentSender<Self>,
    ) {
        self.refresh_senders(&mut rows);
        group_rows(&mut rows, None, None);
        splice_rows(&self.messages, 0, 0, rows);
        self.refresh_receipts();
        self.scroll_to_bottom();
        self.begin_loading(sender);
        self.request_sync_page(chat_id, sender);
    }

    fn feed(&self, chat_id: i64) -> Feed {
        Feed {
            chat_id,
            part: self.thread.as_ref().map(|thread| match &thread.kind {
                Kind::Topic(topic) => Part::Topic(topic.forum_topic_id),
                Kind::Saved(_) => Part::Saved(thread.id),
                Kind::Comments { .. } => Part::Comments(thread.id),
            }),
            is_schedule: self.is_schedule,
        }
    }

    pub(super) fn begin_loading(&mut self, sender: &ComponentSender<Self>) {
        self.is_loading = true;
        if !self.messages.is_empty() {
            return;
        }

        let (generation, sender) = (self.generation, sender.clone());
        glib::timeout_add_local_once(SKELETON_DELAY, move || {
            sender.input(HistoryMsg::SkeletonDue(generation));
        });
    }

    pub(super) fn request_local_page(
        &self,
        chat_id: i64,
        from_message_id: i64,
        sender: &ComponentSender<Self>,
    ) {
        let generation = self.generation;
        request_history(
            sender,
            self.feed(chat_id),
            from_message_id,
            0,
            true,
            move |chat_id, messages| HistoryCmd::LocalHistory {
                chat_id,
                generation,
                messages,
            },
        );
    }

    pub(super) fn request_sync_page(&self, chat_id: i64, sender: &ComponentSender<Self>) {
        let generation = self.generation;
        request_history(
            sender,
            self.feed(chat_id),
            0,
            0,
            false,
            move |chat_id, messages| HistoryCmd::SyncHistory {
                chat_id,
                generation,
                messages,
            },
        );
    }

    pub(super) fn show_local_history(
        &mut self,
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        if messages.is_empty() {
            if self.messages.is_empty() {
                self.is_loading = false;
                self.load_older(sender);
            } else {
                self.request_sync_page(chat_id, sender);
            }
            return;
        }

        let is_first_page = self.messages.is_empty();
        self.insert_messages(0, &messages, sender);
        if is_first_page {
            self.scroll_to_bottom();
        }

        if self.messages.len() < MIN_LOADED {
            let oldest_id = self.messages.get(0).map_or(0, |item| item.borrow().id);
            self.request_local_page(chat_id, oldest_id, sender);
        } else {
            self.request_sync_page(chat_id, sender);
        }
    }

    pub(super) fn merge_history(
        &mut self,
        chat_id: i64,
        generation: u64,
        page: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        self.is_loading = false;
        self.has_more = !page.is_empty();
        let was_at_bottom = self.is_at_bottom();

        let page_ids: Vec<i64> = page.iter().map(|message| message.id).collect();
        if !overlaps(&self.message_ids(), &page_ids) {
            self.messages.clear();
            self.insert_messages(0, &page, sender);
            self.scroll_to_bottom();
        } else if self.merge_page(&page, sender) && was_at_bottom {
            self.scroll_to_bottom();
        }
        if self.has_more && self.messages.len() < MIN_LOADED {
            self.load_older(sender);
        }
    }

    /// Returns whether newer messages were added.
    pub(super) fn merge_page(&mut self, page: &[Message], sender: &ComponentSender<Self>) -> bool {
        let loaded = self.message_ids();
        let page_ids: Vec<i64> = page.iter().map(|message| message.id).collect();
        let missing = split_missing(&loaded, &page_ids);
        let pick = |ids: &[i64]| -> Vec<Message> {
            page.iter()
                .filter(|message| ids.contains(&message.id))
                .cloned()
                .collect()
        };

        // Latest position first, so the earlier ones stay valid.
        if !missing.newer.is_empty() {
            let end = self.messages.len();
            self.insert_messages(end, &pick(&missing.newer), sender);
        }
        for (position, ids) in middle_runs(&loaded, &missing.middle) {
            let position = u32::try_from(position).unwrap_or_default();
            self.insert_messages(position, &pick(&ids), sender);
        }
        if !missing.older.is_empty() {
            self.insert_gradually(End::Top, &pick(&missing.older), sender);
        }
        !missing.newer.is_empty()
    }

    /// The database page may lack the target itself: then the view scrolls once it arrives.
    pub(super) fn merge_around(
        &mut self,
        chat_id: i64,
        generation: u64,
        page: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        self.is_loading = false;
        self.merge_page(&page, sender);
        self.has_newer = self.newest_id() < Some(self.last_message_id());
        if let Some(target_id) = self.pending_target {
            self.scroll_to_target(target_id, sender);
        }
        self.give_up_unread();
    }

    pub(super) fn message_ids(&self) -> Vec<i64> {
        (0..self.messages.len())
            .filter_map(|position| self.messages.get(position).map(|item| item.borrow().id))
            .collect()
    }

    pub(super) fn reset_history(&mut self) {
        self.glide.stop();
        self.arriving = None;
        self.ahead = Ahead::default();
        self.messages.clear();
        self.generation += 1;
        self.shows_skeleton = false;
        self.reveals_unread = None;
        self.pending_target = None;
        self.awaits_highlight = None;
        self.awaits_place = None;
        self.lit_row = None;
        self.is_loading = false;
        self.has_more = true;
        self.has_newer = false;
        self.is_at_bottom = true;
        self.unseen_count = 0;
        self.unread_line = None;
        self.has_unread = false;
        self.sticky_day.clear();
    }

    /// Turns ✓ into ✓✓ for outgoing messages up to the last one the peer read.
    /// Walks from the newest message and stops at the first one already marked read.
    pub(super) fn refresh_receipts(&mut self) {
        let last_read_id = self
            .chat_id
            .and_then(|id| {
                self.store
                    .borrow()
                    .chats
                    .get(&id)
                    .map(|c| c.last_read_outbox_message_id)
            })
            .unwrap_or_default();

        let is_due = |row: &MessageRow| row.receipt == Receipt::Sent && row.id <= last_read_id;
        for row in self.waiting_rows().filter(|row| is_due(row)) {
            row.receipt = Receipt::Read;
        }
        // Every change of the chat comes here: most find nothing to do and copy no row.
        for position in (0..self.messages.len()).rev() {
            let Some(item) = self.messages.get(position) else {
                continue;
            };
            let row = item.borrow();
            if row.receipt == Receipt::Read {
                break;
            }
            if !is_due(&row) {
                continue;
            }

            let read = MessageRow {
                receipt: Receipt::Read,
                ..row.clone()
            };
            drop(row);
            self.set_row(position, read);
        }
    }

    /// Not for a chat that may fit the screen: the shapes would be gone in a moment.
    pub(super) fn show_older(&self) {
        let is_shown = self.has_more && !self.is_schedule && self.messages.len() >= MIN_LOADED;
        self.older.show(&self.messages.view, is_shown);
    }

    pub(super) fn load_older(&mut self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        if self.is_loading || self.arriving.is_some() || !self.has_more {
            return;
        }

        self.begin_loading(sender);
        let generation = self.generation;
        let from_message_id = self.messages.get(0).map_or(0, |item| item.borrow().id);
        request_history(
            sender,
            self.feed(chat_id),
            from_message_id,
            0,
            false,
            move |chat_id, messages| HistoryCmd::History {
                chat_id,
                generation,
                messages,
            },
        );
    }

    /// After a jump: the next page below the newest loaded message.
    pub(super) fn load_newer(&mut self, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        let Some(newest_id) = self.newest_id() else {
            return;
        };
        if self.is_loading || self.arriving.is_some() || !self.has_newer {
            return;
        }

        self.is_loading = true;
        let generation = self.generation;
        request_history(
            sender,
            self.feed(chat_id),
            newest_id,
            1 - PAGE_SIZE,
            false,
            move |chat_id, messages| HistoryCmd::Newer {
                chat_id,
                generation,
                messages,
            },
        );
    }

    pub(super) fn prepend_history(
        &mut self,
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        self.is_loading = false;
        self.has_more = !messages.is_empty();
        let is_first_page = self.messages.is_empty();
        if is_first_page && self.transition.is_held() {
            self.hold_view();
        }

        self.insert_gradually(End::Top, &messages, sender);
        if !self.has_more {
            self.settle();
            self.insert_post(sender);
        }

        if is_first_page {
            self.scroll_to_bottom();
        }
        if self.has_more && self.messages.len() < MIN_LOADED {
            self.load_older(sender);
        }
    }

    pub(super) fn append_newer(
        &mut self,
        chat_id: i64,
        generation: u64,
        messages: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        self.is_loading = false;
        let newest_id = self.newest_id().unwrap_or_default();
        let newer: Vec<Message> = messages.into_iter().filter(|m| m.id > newest_id).collect();
        if newer.is_empty() {
            self.has_newer = false;
            return;
        }

        // Too little was loaded below the line for it to stand at the top.
        let fills_up = self.is_unread_line_shown() && self.is_at_bottom();
        self.insert_gradually(End::Bottom, &newer, sender);
        self.has_newer = self.newest_id() < Some(self.last_message_id());
        if fills_up {
            self.settle();
            self.scroll_to_unread();
        }
    }

    /// The page around a search hit replaces the history; the hit scrolls into view.
    pub(super) fn show_around(
        &mut self,
        chat_id: i64,
        generation: u64,
        target_id: i64,
        messages: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        self.show_around_page(target_id, &messages, sender);
        self.give_up_unread();
    }

    pub(super) fn show_local_around(
        &mut self,
        chat_id: i64,
        generation: u64,
        target_id: i64,
        messages: Vec<Message>,
        sender: &ComponentSender<Self>,
    ) {
        if self.chat_id != Some(chat_id) || self.generation != generation {
            return;
        }

        // The database often has only the target itself or a few messages beside it: the rest
        // would push it out of the view as it arrives.
        let is_partial = messages.len() < MIN_LOADED as usize
            || messages.iter().all(|message| message.id != target_id);
        if messages.is_empty() || (is_partial && self.awaits_target()) {
            self.request_around(chat_id, target_id, AroundKind::Network, sender);
            return;
        }

        self.show_around_page(target_id, &messages, sender);
        self.is_loading = true;
        self.request_around(chat_id, target_id, AroundKind::Sync, sender);
    }

    pub(super) fn show_around_page(
        &mut self,
        target_id: i64,
        messages: &[Message],
        sender: &ComponentSender<Self>,
    ) {
        self.is_loading = false;
        // Loading may have outlasted the first hold, or almost.
        if self.awaits_target() || self.reveals_unread.is_some() {
            self.hold_view();
        }
        self.insert_messages(0, messages, sender);
        if self.thread.as_ref().is_some_and(|t| t.is_post(target_id)) {
            self.insert_post(sender);
        }
        self.has_newer = self.newest_id() < Some(self.last_message_id());
        self.is_at_bottom = !self.has_newer;
        self.scroll_to_target(target_id, sender);
    }

    pub(super) fn scroll_to_target(&mut self, target_id: i64, sender: &ComponentSender<Self>) {
        if self.reveals_unread.is_some() {
            return self.reveal_unread();
        }
        let Some(position) = self.messages.find(|row| row.id == target_id) else {
            return;
        };
        let position = self.album_run(position).start;
        self.pending_target = None;
        self.glide.stop();
        let target = self
            .awaits_highlight
            .take_if(|target| target.message_id == target_id);
        self.messages
            .view
            .scroll_to(position, gtk::ListScrollFlags::NONE, None);
        if let Some(target) = &target {
            self.light_up(position, target, sender);
        }
        if let Some(place) = self.awaits_place.take_if(|(id, _)| *id == target_id) {
            self.put_back(place);
        }
    }

    /// Inserts a TDLib page (newest first) at `position` with one `items-changed`: rows are
    /// built oldest first (so replies find quotes inside the page), grouped, then spliced
    /// in. Only the two neighbours outside the page are regrouped afterwards.
    pub(super) fn insert_messages(
        &mut self,
        position: u32,
        messages: &[Message],
        sender: &ComponentSender<Self>,
    ) {
        let rows = self.page_rows(position, messages, sender);
        let count = u32::try_from(rows.len()).unwrap_or_default();
        if position == 0 {
            self.glide.leave_top();
        }
        splice_rows(&self.messages, position, 0, rows);

        if let Some(previous) = position.checked_sub(1) {
            self.regroup(previous);
        }
        self.regroup(position + count);
        self.note_page(messages, sender);
    }

    /// The rows of a page with the look they have at `position`.
    pub(super) fn page_rows(
        &self,
        position: u32,
        messages: &[Message],
        sender: &ComponentSender<Self>,
    ) -> Vec<MessageRow> {
        let mut rows: Vec<MessageRow> = Vec::with_capacity(messages.len());
        for message in messages.iter().rev() {
            let row = self.build_row(message, sender, false, &rows);
            rows.push(row);
        }

        let previous = position.checked_sub(1).and_then(|p| self.row_at(p));
        let next = self.row_at(position);
        group_rows(&mut rows, previous.as_ref(), next.as_ref());
        rows
    }

    /// Reports the page as viewed, but for the unread messages: they wait until the user is there.
    pub(super) fn note_page(&mut self, messages: &[Message], sender: &ComponentSender<Self>) {
        self.note_waiting(messages);
        let last_read_id = self.last_read_id();
        messages
            .iter()
            .filter(|message| !message.is_outgoing && message.id > last_read_id)
            .for_each(|message| self.note_effect(message));
        let read = messages
            .iter()
            .map(|m| m.id)
            .filter(|&id| id <= last_read_id);
        self.mark_read(self.waiting.without(read));
        self.has_unread |= messages
            .iter()
            .any(|message| message.id > last_read_id && !message.is_outgoing);
        self.look_soon(sender);
    }

    /// Replaces the history with the page around `message_id`.
    pub(super) fn jump_to(&mut self, message_id: i64, sender: &ComponentSender<Self>) {
        self.reset_history();
        self.load_around(message_id, sender);
    }

    pub(super) fn load_around(&mut self, message_id: i64, sender: &ComponentSender<Self>) {
        let Some(chat_id) = self.chat_id else {
            return;
        };
        self.begin_loading(sender);
        self.pending_target = Some(message_id);
        let kind = match HistorySource::current() {
            HistorySource::Tdlib if self.thread.is_none() => AroundKind::Local,
            _ => AroundKind::Network,
        };
        self.request_around(chat_id, message_id, kind, sender);
    }

    pub(super) fn request_around(
        &self,
        chat_id: i64,
        target_id: i64,
        kind: AroundKind,
        sender: &ComponentSender<Self>,
    ) {
        let generation = self.generation;
        // What is unread fills the screen, with little above it.
        let newer = if self.reveals_unread.is_some() {
            PAGE_SIZE * 4 / 5
        } else {
            PAGE_SIZE / 2
        };
        request_history(
            sender,
            self.feed(chat_id),
            target_id,
            -newer,
            kind == AroundKind::Local,
            move |chat_id, messages| match kind {
                AroundKind::Local => HistoryCmd::LocalAround {
                    chat_id,
                    generation,
                    target_id,
                    messages,
                },
                AroundKind::Network => HistoryCmd::Around {
                    chat_id,
                    generation,
                    target_id,
                    messages,
                },
                AroundKind::Sync => HistoryCmd::SyncAround {
                    chat_id,
                    generation,
                    messages,
                },
            },
        );
    }

    /// The scroll-down button: after a jump it reloads the latest page.
    pub(super) fn jump_to_latest(&mut self, sender: &ComponentSender<Self>) {
        self.hold_view();
        if !self.has_newer {
            self.scroll_to_bottom();
            return;
        }

        self.reset_history();
        self.load_older(sender);
    }

    /// Prefetches ahead in both directions, tracks the jump button and the sticky
    /// day. Returns whether the visible state changed.
    pub(super) fn on_scroll(&mut self, sender: &ComponentSender<Self>) -> bool {
        frame_log::scrolled();
        let Some(adjustment) = self.messages.view.vadjustment() else {
            return false;
        };
        let (value, page) = (adjustment.value(), adjustment.page_size());
        if value - older::height(&self.messages.view) < PREFETCH_SCREENS * page {
            self.load_older(sender);
        }
        if value + (PREFETCH_SCREENS + 1.0) * page > adjustment.upper() {
            self.load_newer(sender);
        }

        self.look_soon(sender);
        let is_at_bottom = self.is_at_bottom();
        if !is_at_bottom {
            self.fetch_ahead(sender);
        }
        let sticky_day = if value > 0.0 {
            self.top_day()
        } else {
            String::new()
        };
        let sees_end = is_at_bottom && self.is_watched();
        let has_unseen = sees_end && self.unseen_count > 0;
        if is_at_bottom == self.is_at_bottom && !has_unseen && sticky_day == self.sticky_day {
            return false;
        }

        self.is_at_bottom = is_at_bottom;
        self.sticky_day = sticky_day;
        if sees_end {
            self.unseen_count = 0;
        }
        true
    }

    pub(super) fn mark_unread_loaded(&self) {
        let last_read_id = self.last_read_id();
        let ids = self.message_ids().into_iter();
        let unread = self.waiting.without(ids.filter(|&id| id > last_read_id));

        if !unread.is_empty() {
            self.mark_read(unread);
        }
    }

    /// Day of the row under the top edge.
    pub(super) fn top_day(&self) -> String {
        self.find_top_row()
            .and_then(|row| Some(id_and_day(&row)?.1))
            .unwrap_or_default()
    }

    /// `pick` gives every row it passes its style, too early to share it with other rows, so
    /// it only runs once the last one left the top.
    fn find_top_row(&self) -> Option<gtk::Widget> {
        const EDGE: f32 = 8.0;
        let view = &self.messages.view;
        let is_at_top = |row: &gtk::Widget| {
            row.is_mapped()
                && row
                    .compute_point(view, &gtk::graphene::Point::zero())
                    .is_some_and(|top| (top.y()..top.y() + row.height() as f32).contains(&EDGE))
        };
        if let Some(row) = self.top_row.upgrade().filter(is_at_top) {
            return Some(row);
        }

        let x = f64::from(view.width()) / 2.0;
        let widget = view.pick(x, f64::from(EDGE), gtk::PickFlags::DEFAULT)?;
        let row = row_root(&widget, view)?;
        self.top_row.set(Some(&row));
        Some(row)
    }

    pub(super) fn is_at_bottom(&self) -> bool {
        let Some(adjustment) = self.messages.view.vadjustment() else {
            return true;
        };
        adjustment.value() + adjustment.page_size() >= adjustment.upper() - NEAR_END
    }

    pub(super) fn scroll_to_bottom(&self) {
        let count = self.messages.len();
        if count == 0 {
            return;
        }
        self.glide.stop();

        self.messages
            .view
            .scroll_to(count - 1, gtk::ListScrollFlags::NONE, None);
        self.glide.follow_bottom();
        self.reveal_when(
            |view| {
                view.vadjustment()
                    .is_none_or(|a| a.value() + a.page_size() >= a.upper() - 1.0)
            },
            |_| (),
        );
    }

    /// At the bottom, or on the way there: a new row counts only after its layout. Rows that a
    /// jump has just put there have no layout yet, and would seem to end on the screen.
    pub(super) fn stays_at_bottom(&self) -> bool {
        !self.has_newer
            && (self.glide.is_following() || !self.transition.is_held() && self.is_at_bottom())
    }
}

/// Sets grouping flags inside a page, against its neighbours in the list.
pub(super) fn group_rows(
    rows: &mut [MessageRow],
    previous: Option<&MessageRow>,
    next: Option<&MessageRow>,
) {
    for index in 0..rows.len() {
        let (before, rest) = rows.split_at_mut(index);
        let Some((current, after)) = rest.split_first_mut() else {
            continue;
        };
        current.regroup(before.last().or(previous), after.first().or(next));
    }
    album::combine(rows);
}

/// Replaces `removed` rows at `position` with `rows` in one `items-changed`.
/// `TypedListView` has no splice; unsorted and unfiltered, its selection model wraps the
/// `gio::ListStore` of `BoxedAnyObject`s directly.
#[track_caller]
pub(super) fn splice_rows(
    list: &TypedListView<MessageRow, gtk::NoSelection>,
    position: u32,
    removed: u32,
    rows: Vec<MessageRow>,
) {
    let Some(store) = list
        .selection_model
        .model()
        .and_downcast::<gio::ListStore>()
    else {
        return;
    };
    if position + removed > store.n_items() {
        eprintln!(
            "splice past the end: {position} + {removed} > {} at {}",
            store.n_items(),
            std::panic::Location::caller()
        );
        return;
    }
    let objects: Vec<glib::BoxedAnyObject> =
        rows.into_iter().map(glib::BoxedAnyObject::new).collect();
    store.splice(position, removed, &objects);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AroundKind {
    Local,
    Network,
    Sync,
}

/// A history that answered with no messages and has nothing more to load.
pub(super) fn answered_empty(row_count: u32, is_loading: bool, has_more: bool) -> bool {
    row_count == 0 && !is_loading && !has_more
}

/// Latest index first, so inserting one run doesn't shift the next. `loaded` is ascending.
pub(super) fn middle_runs(loaded: &[i64], middle: &[i64]) -> Vec<(usize, Vec<i64>)> {
    let mut runs: Vec<(usize, Vec<i64>)> = Vec::new();

    for &id in middle {
        let index = loaded.partition_point(|&loaded_id| loaded_id < id);
        match runs.iter_mut().find(|(run_index, _)| *run_index == index) {
            Some((_, ids)) => ids.push(id),
            None => runs.push((index, vec![id])),
        }
    }
    runs.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
    runs
}

/// Whether a network page reaches back to the loaded rows (both ascending ids for
/// `loaded`). More messages than one page arrived while a cached chat was closed would
/// otherwise leave a hole that paging from the oldest row never fills.
pub(super) fn overlaps(loaded: &[i64], page: &[i64]) -> bool {
    let (Some(&newest_loaded), Some(&oldest_page)) = (loaded.last(), page.iter().min()) else {
        return true;
    };
    oldest_page <= newest_loaded
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Missing {
    pub(super) older: Vec<i64>,
    /// Inside the loaded range (a gap in TDLib's database).
    pub(super) middle: Vec<i64>,
    pub(super) newer: Vec<i64>,
}

/// `loaded` is ascending.
pub(super) fn split_missing(loaded: &[i64], page: &[i64]) -> Missing {
    let (first, last) = (loaded.first().copied(), loaded.last().copied());
    let mut missing = Missing::default();

    for &id in page {
        if loaded.binary_search(&id).is_ok() {
            continue;
        }
        match (first, last) {
            (Some(first), _) if id < first => missing.older.push(id),
            (_, Some(last)) if id < last => missing.middle.push(id),
            _ => missing.newer.push(id),
        }
    }
    missing
}
