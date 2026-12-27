//! The emoji picked last, kept in ggram's data directory.

use super::board::Item;
use crate::libs::paths::account_file;

const FILE: &str = "recent-emoji";
/// Three rows.
const LIMIT: usize = 27;
/// Fill up the rows until enough are picked.
const POPULAR: [&str; LIMIT] = [
    "😂", "❤️", "👍", "😍", "🤣", "😊", "🙏", "😘", "🥰", "😭", "🔥", "😁", "🎉", "😅", "🤔", "👌",
    "😎", "😢", "😉", "🤗", "💪", "👏", "🙂", "😱", "🥺", "💔", "✨",
];

/// Always the same number, so the sections below keep their places.
pub fn items(allows_custom: bool) -> Vec<Item> {
    let text = std::fs::read_to_string(account_file(FILE)).unwrap_or_default();
    fill_up(text.lines().map(parse), allows_custom)
}

fn fill_up(picked: impl Iterator<Item = Item>, allows_custom: bool) -> Vec<Item> {
    let popular = POPULAR.map(|text| Item::Emoji(text.to_owned(), None));
    let mut items: Vec<Item> = Vec::new();
    for item in picked.chain(popular) {
        let is_allowed = allows_custom || matches!(item, Item::Emoji(..));
        if is_allowed && !items.iter().any(|other| line(other) == line(&item)) {
            items.push(item);
        }
    }
    items.truncate(LIMIT);
    items
}

/// `item` is an emoji or a custom one's id.
pub fn add(item: &Item) {
    let old = std::fs::read_to_string(account_file(FILE)).unwrap_or_default();
    let new = line(item);
    let others = old.lines().filter(|other| *other != new);
    let lines: Vec<&str> = [new.as_str()]
        .into_iter()
        .chain(others)
        .take(LIMIT)
        .collect();
    if let Err(error) = std::fs::write(account_file(FILE), lines.join("\n")) {
        eprintln!("Can't save the recent emoji: {error}");
    }
}

fn line(item: &Item) -> String {
    match item {
        Item::Emoji(text, _) => text.clone(),
        Item::Custom(id) => format!("custom {id}"),
        _ => String::new(),
    }
}

fn parse(line: &str) -> Item {
    let id = line.strip_prefix("custom ").and_then(|id| id.parse().ok());
    id.map_or_else(|| Item::Emoji(line.to_owned(), None), Item::Custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_come_first_and_popular_fill_up() {
        let picked = || ["custom 7", "🐻", "👍"].into_iter().map(parse);
        let lines = |allows_custom| -> Vec<String> {
            fill_up(picked(), allows_custom).iter().map(line).collect()
        };
        assert_eq!(lines(true)[..4], ["custom 7", "🐻", "👍", "😂"]);
        assert_eq!(lines(false)[..3], ["🐻", "👍", "😂"]);
        assert_eq!((lines(true).len(), lines(false).len()), (LIMIT, LIMIT));
        assert_eq!(lines(true).iter().filter(|line| *line == "👍").count(), 1);
    }
}
