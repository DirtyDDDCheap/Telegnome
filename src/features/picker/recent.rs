//! The emoji picked last, kept in ggram's data directory.

use crate::libs::paths::data_file;

const FILE: &str = "recent-emoji";
const LIMIT: usize = 27;

pub fn load() -> Vec<String> {
    let text = std::fs::read_to_string(data_file(FILE)).unwrap_or_default();
    text.lines().take(LIMIT).map(str::to_owned).collect()
}

pub fn add(emoji: &str) {
    let mut recent = load();
    recent.retain(|other| other != emoji);
    recent.insert(0, emoji.to_owned());
    recent.truncate(LIMIT);
    let _ = std::fs::write(data_file(FILE), recent.join("\n"));
}
