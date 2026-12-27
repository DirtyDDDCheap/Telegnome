//! What a message replies to, above its text.

use std::cell::OnceCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk::{self, gdk, prelude::*};

use super::{Reply, dress};
use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE};
use crate::components::new_row::part;
use crate::components::thumbnail::Thumbnail;
use crate::features::media::animation::set_resting;

/// Longer names don't widen a bubble.
const NAME_CHARS: i32 = 30;

/// Its widgets are made for the first reply that the row shows: most messages are none.
#[derive(Clone)]
pub(super) struct ReplyQuote {
    pub(super) root: gtk::Box,
    is_list: bool,
    content: Rc<OnceCell<Content>>,
}

struct Content {
    thumbnail: Thumbnail,
    author: gtk::Label,
    text: gtk::Label,
    emoji: EmojiLabel,
    mark: gtk::Image,
}

impl ReplyQuote {
    pub(super) fn new(is_list: bool) -> Self {
        let root = part()
            .css_classes(["reply-quote"])
            .spacing(8)
            .visible(false)
            .build();
        Self {
            root,
            is_list,
            content: Rc::default(),
        }
    }

    pub(super) fn bind(&self, reply: Option<&Reply>, has_name_colors: bool) {
        self.root.set_visible(reply.is_some());
        let Some(reply) = reply else { return };

        dress(&self.root, reply.accent.filter(|_| has_name_colors));
        let content = self.content();
        content.author.set_label(&reply.author);
        content.author.set_visible(!reply.author.is_empty());
        content.text.set_markup(&reply.markup);
        content.emoji.bind(reply.places.clone());
        content.thumbnail.show_preview(reply.image.as_ref());
        content.mark.set_visible(reply.quote.is_some());
    }

    pub(super) fn color(&self) -> gdk::RGBA {
        self.content().author.color()
    }

    fn content(&self) -> &Content {
        self.content
            .get_or_init(|| Content::new(&self.root, self.is_list))
    }
}

impl Content {
    fn new(root: &gtk::Box, is_list: bool) -> Self {
        let thumbnail = Thumbnail::new();
        let author = gtk::Label::builder()
            .css_classes(["reply-author"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .max_width_chars(NAME_CHARS)
            .build();
        // Asks for no width: a bubble is as wide as its message or the name in the reply. In a
        // list it is as wide as it needs, up to the times.
        let text = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .max_width_chars(if is_list { -1 } else { 0 })
            .build();
        let emoji = EmojiLabel::new(&text, PREVIEW_SIDE);
        set_resting(&emoji.root, true);
        let lines = part()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        lines.append(&author);
        lines.append(&emoji.root);
        let mark = gtk::Image::builder()
            .css_classes(["reply-author"])
            .icon_name("ggram-quote-symbolic")
            .pixel_size(12)
            .valign(gtk::Align::Start)
            .tooltip_text(gettext("Quote"))
            .build();
        root.append(&thumbnail.root);
        root.append(&lines);
        root.append(&mark);
        Self {
            thumbnail,
            author,
            text,
            emoji,
            mark,
        }
    }
}
