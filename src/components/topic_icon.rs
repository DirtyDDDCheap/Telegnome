//! The mark of a topic: its custom emoji, or a coloured bubble with the first letter.

use relm4::gtk;
use relm4::gtk::prelude::*;
use tdlib_rs::types::{ForumTopicIcon, ForumTopicInfo};

use super::custom_emoji::CustomEmoji;
use crate::components::classes::Classes;
use crate::features::media::animation::set_resting;

/// The only colours that Telegram takes, with the style class for each.
pub const COLORS: [(i32, &str); 6] = [
    (0x6F_B9F0, "topic-blue"),
    (0xFF_D67E, "topic-yellow"),
    (0xCB_86DB, "topic-violet"),
    (0x8E_EE98, "topic-green"),
    (0xFF_93B2, "topic-rose"),
    (0xFB_6F5F, "topic-red"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct TopicMark {
    pub letter: String,
    pub color: i32,
    /// 0 for a topic without one.
    pub emoji_id: i64,
}

impl TopicMark {
    pub fn of(info: &ForumTopicInfo) -> Self {
        if info.is_general {
            return Self {
                letter: "#".into(),
                color: 0,
                emoji_id: 0,
            };
        }
        Self::new(&info.name, &info.icon)
    }

    pub fn new(name: &str, icon: &ForumTopicIcon) -> Self {
        Self {
            letter: first_letter(name),
            color: icon.color,
            emoji_id: icon.custom_emoji_id,
        }
    }

    fn color_class(&self) -> &'static str {
        COLORS
            .iter()
            .find(|(color, _)| *color == self.color)
            .map_or("topic-grey", |(_, class)| class)
    }
}

fn first_letter(name: &str) -> String {
    name.trim()
        .chars()
        .find(|letter| letter.is_alphanumeric())
        .map(|letter| letter.to_uppercase().collect())
        .unwrap_or_default()
}

pub struct TopicIcon {
    pub root: gtk::Box,
    emoji: CustomEmoji,
    bubble: gtk::Label,
}

impl TopicIcon {
    pub fn new(side: i32) -> Self {
        let emoji = CustomEmoji::new(side);
        let bubble = gtk::Label::builder()
            .width_request(side)
            .height_request(side)
            .build();
        let size = gtk::pango::AttrSize::new_size_absolute(side / 2 * gtk::pango::SCALE);
        let attributes = gtk::pango::AttrList::new();
        attributes.insert(size);
        bubble.set_attributes(Some(&attributes));
        let root = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        // A list of moving icons would never let the screen rest.
        set_resting(&root, true);
        root.append(emoji.root());
        root.append(&bubble);
        Self {
            root,
            emoji,
            bubble,
        }
    }

    pub fn set(&self, mark: &TopicMark) {
        let has_emoji = mark.emoji_id != 0;
        if has_emoji {
            self.emoji.show(mark.emoji_id);
        } else {
            self.emoji.clear();
        }
        self.emoji.root().set_visible(has_emoji);
        self.bubble.set_visible(!has_emoji);
        self.bubble.set_label(&mark.letter);
        self.bubble
            .put_css_classes(&["topic-bubble", mark.color_class()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bubble_shows_the_first_letter_of_the_name() {
        assert_eq!(first_letter("  гори та ліси"), "Г");
        assert_eq!(first_letter("🏔 huts"), "H");
        assert_eq!(first_letter("🏔"), "");
    }
}
