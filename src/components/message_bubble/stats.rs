//! A channel post's views and comments. Both change all the time, so the row that shows them
//! is told to read them again: replacing it would cost the list its place.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};
use tdlib_rs::types::MessageInteractionInfo;

use crate::components::faces::{self, Face, MAX_FACES};
use crate::components::new_row::part;
use crate::components::receipt;
use crate::features::message_effect::Mark;
use crate::libs::format;
use crate::modules::message_body::Receipt;
use crate::modules::store::Store;

/// Shows the message's current stats.
pub const STATS_ACTION: &str = "row.stats";
const FACE: i32 = 22;

pub type SharedStats = Rc<RefCell<Stats>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// 0 for messages that aren't channel posts.
    pub views: i32,
    /// Set for the posts of a channel with a discussion group.
    pub comments: Option<Comments>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comments {
    pub count: i32,
    pub has_unread: bool,
    pub repliers: Vec<Face>,
}

impl Stats {
    /// Groups count the replies to a message too, but only a channel's are its comments.
    pub fn of(info: Option<&MessageInteractionInfo>, is_channel: bool, store: &Store) -> Self {
        let Some(info) = info else {
            return Self::default();
        };
        let replies = info.reply_info.as_ref().filter(|_| is_channel);
        Self {
            views: info.view_count,
            comments: replies.map(|replies| Comments {
                count: replies.reply_count,
                has_unread: replies.last_read_inbox_message_id != 0
                    && replies.last_message_id > replies.last_read_inbox_message_id,
                repliers: replies
                    .recent_replier_ids
                    .iter()
                    .take(MAX_FACES)
                    .map(|id| Face::of(store, id))
                    .collect(),
            }),
        }
    }
}

/// When a message was sent and what became of it.
#[derive(Clone, Debug, Default)]
pub struct Stamp {
    pub is_edited: bool,
    pub receipt: Receipt,
    pub time: String,
    pub message_id: i64,
    /// Of the animation that came with the message, or 0.
    pub effect_id: i64,
}

/// About as wide as the mark that says what became of a message.
const RECEIPT_CHARS: i32 = 2;
const VIEWS_CHARS: i32 = 4;

/// The views and the time, in the text row or on a chip over a picture.
#[derive(Clone)]
pub struct Meta {
    pub root: gtk::Box,
    /// The eye and the number, made for the first post of a channel.
    views: Rc<OnceCell<(gtk::Image, gtk::Label)>>,
    /// Made for the first message with an effect.
    mark: Rc<OnceCell<Mark>>,
    edited: gtk::Label,
    date: gtk::Label,
    receipt: gtk::Image,
    /// Before all other parts when the times of all messages stand in a column: as wide as
    /// what this message lacks, so that nothing parts the rest.
    room: Rc<OnceCell<gtk::Label>>,
}

impl Meta {
    pub fn new(classes: &[&str]) -> Self {
        let receipt = receipt::image();
        relm4::view! {
            #[name = "root"]
            part().build() -> gtk::Box {
                set_css_classes: classes,
                set_spacing: 3,
                set_halign: gtk::Align::End,
                set_valign: gtk::Align::End,

                #[name = "edited"]
                gtk::Label {
                    set_visible: false,
                },
                #[name = "date"]
                gtk::Label {},
                append: &receipt,
            }
        }
        Self {
            root,
            views: Rc::default(),
            mark: Rc::default(),
            edited,
            date,
            receipt,
            room: Rc::default(),
        }
    }

    /// About the same width for every message, so that all of them end at one line, and the
    /// mark before the time, so that nothing follows the times.
    pub fn align_in_column(&self) {
        self.root
            .reorder_child_after(&self.date, Some(&self.receipt));
        let room = self.room.get_or_init(gtk::Label::default);
        self.root.prepend(room);
        self.fit_room();
    }

    fn fit_room(&self) {
        let Some(room) = self.room.get() else {
            return;
        };
        let length = |text: &str| i32::try_from(text.chars().count()).unwrap_or_default();
        let time = if format::has_12_hours() { 8 } else { 5 };
        let mut lacks = (time - length(&self.date.label())).max(0);
        if !self.edited.get_visible() {
            lacks += length(&gettext("edited"));
        }
        if !self.receipt.get_visible() {
            lacks += RECEIPT_CHARS;
        }
        if let Some((_, views)) = self.views.get().filter(|(eye, _)| eye.get_visible()) {
            lacks += (VIEWS_CHARS - length(&views.label())).max(0);
        }
        room.set_width_chars(lacks);
    }

    pub fn set_date(&self, stamp: &Stamp) {
        self.set_effect(stamp);
        self.date.set_label(&stamp.time);
        let edited = stamp.is_edited.then(|| gettext("edited"));
        self.edited.set_label(edited.as_deref().unwrap_or_default());
        self.edited.set_visible(stamp.is_edited);
        receipt::show(&self.receipt, stamp.receipt);
        self.fit_room();
    }

    fn set_effect(&self, stamp: &Stamp) {
        if stamp.effect_id == 0 && self.mark.get().is_none() {
            return;
        }
        let mark = self.mark.get_or_init(|| {
            let mark = Mark::new();
            self.root.insert_child_after(&mark.root, self.room.get());
            mark
        });
        mark.show(stamp.message_id, stamp.effect_id);
    }

    pub fn set_views(&self, count: i32) {
        if count <= 0 {
            if let Some((eye, views)) = self.views.get() {
                eye.set_visible(false);
                views.set_visible(false);
                self.fit_room();
            }
            return;
        }
        let (eye, views) = self.views.get_or_init(|| self.make_views());
        eye.set_visible(true);
        views.set_visible(true);
        views.set_label(&format::short_count(count));
        views.update_property(&[gtk::accessible::Property::Label(&format::views(count))]);
        self.fit_room();
    }

    fn make_views(&self) -> (gtk::Image, gtk::Label) {
        let eye = gtk::Image::builder()
            .icon_name("ggram-eye-symbolic")
            .pixel_size(14)
            .build();
        let views = gtk::Label::builder().margin_end(4).build();
        self.root.insert_child_after(&views, self.room.get());
        self.root.insert_child_after(&eye, self.room.get());
        (eye, views)
    }
}

/// The button below a post that opens its comments. Its content is made when a post needs it:
/// few rows do.
pub fn bind_comments(slot: &gtk::Box, message_id: i64, comments: Option<&Comments>) {
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    slot.set_visible(comments.is_some());
    let Some(comments) = comments else {
        return;
    };

    let content = part().spacing(8).build();
    let avatars = faces::stack();
    faces::fill(&avatars, &comments.repliers, FACE);
    let text = if comments.count > 0 {
        format::comments(comments.count)
    } else {
        gettext("Leave a Comment")
    };
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let dot = part()
        .css_classes(["unread-dot"])
        .valign(gtk::Align::Center)
        .visible(comments.has_unread)
        .tooltip_text(gettext("New comments"))
        .build();
    let arrow = gtk::Image::builder()
        .icon_name("ggram-forward-arrow-symbolic")
        .pixel_size(14)
        .build();
    content.append(&avatars);
    content.append(&label);
    content.append(&dot);
    content.append(&arrow);

    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "comments-button"])
        .hexpand(true)
        .build();
    button.set_action_target_value(Some(&glib::Variant::from(message_id)));
    button.set_action_name(Some("msg.open-comments"));
    slot.append(&button);
}
