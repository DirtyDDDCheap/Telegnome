//! What the user searches for in a chat: the rows mark it in their texts.

use std::cell::RefCell;
use std::ops::Range;

use crate::modules::matches;

thread_local! {
    /// The chat and the query.
    static SEARCHED: RefCell<Option<(i64, String)>> = RefCell::default();
}

/// Rows that are drawn from now on mark `query`; empty ends it.
pub fn set(chat_id: i64, query: &str) {
    let query = query.trim();
    SEARCHED.set((!query.is_empty()).then(|| (chat_id, query.to_owned())));
}

/// The bytes of `text` to mark in a message of the chat.
pub fn places_in(chat_id: i64, text: &str) -> Vec<Range<usize>> {
    SEARCHED.with_borrow(|searched| match searched {
        Some((id, query)) if *id == chat_id => matches::find(text, query),
        _ => Vec::new(),
    })
}
