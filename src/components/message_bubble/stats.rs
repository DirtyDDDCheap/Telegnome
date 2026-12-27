//! A channel post's views and comments. Both change all the time, so the row that shows them
//! is told to read them again: replacing it would cost the list its place.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};
use tdlib_rs::types::{File, MessageInteractionInfo};

use crate::components::{avatar, receipt};
use crate::libs::format;
use crate::modules::message_body::Receipt;
use crate::modules::store::Store;

/// Shows the message's current stats.
pub const STATS_ACTION: &str = "row.stats";
const MAX_REPLIERS: usize = 3;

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
    pub repliers: Vec<Replier>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replier {
    pub name: String,
    pub photo: Option<File>,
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
                    .take(MAX_REPLIERS)
                    .map(|id| Replier {
                        name: store.sender_name(id),
                        photo: store.sender_photo(id).cloned(),
                    })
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
}

/// The views and the time, in the text row or on a chip over a picture.
#[derive(Clone)]
pub struct Meta {
    pub root: gtk::Box,
    eye: gtk::Image,
    views: gtk::Label,
    edited: gtk::Label,
    date: gtk::Label,
    receipt: gtk::Image,
    /// Every part has its place then, also when it is empty.
    is_column: Cell<bool>,
}

impl Meta {
    pub fn new(classes: &[&str]) -> Self {
        let receipt = receipt::image();
        relm4::view! {
            #[name = "root"]
            gtk::Box {
                set_css_classes: classes,
                set_spacing: 3,
                set_halign: gtk::Align::End,
                set_valign: gtk::Align::End,

                #[name = "eye"]
                gtk::Image {
                    set_icon_name: Some("ggram-eye-symbolic"),
                    set_pixel_size: 14,
                    set_visible: false,
                },
                #[name = "views"]
                gtk::Label {
                    set_margin_end: 4,
                    set_visible: false,
                },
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
            eye,
            views,
            edited,
            date,
            receipt,
            is_column: Cell::default(),
        }
    }

    /// The same width for every message, so that all of them end at one line, and the mark
    /// before the time, so that nothing follows the times.
    pub fn align_in_column(&self) {
        self.is_column.set(true);
        self.root
            .reorder_child_after(&self.date, Some(&self.receipt));
        let edited = i32::try_from(gettext("edited").chars().count()).unwrap_or(-1);
        self.edited.set_width_chars(edited);
        self.edited.set_xalign(1.0);
        self.receipt.set_width_request(self.receipt.pixel_size());
        let time = if format::has_12_hours() { 8 } else { 5 };
        self.date.set_width_chars(time);
        self.date.set_xalign(1.0);
        self.views.set_width_chars(4);
        self.views.set_xalign(0.0);
    }

    pub fn set_date(&self, stamp: &Stamp) {
        let is_column = self.is_column.get();
        self.date.set_label(&stamp.time);
        let edited = stamp.is_edited.then(|| gettext("edited"));
        self.edited.set_label(edited.as_deref().unwrap_or_default());
        self.edited.set_visible(is_column || stamp.is_edited);
        receipt::show(&self.receipt, stamp.receipt);
        if is_column {
            self.receipt.set_visible(true);
        }
    }

    pub fn set_views(&self, count: i32) {
        let is_shown = count > 0;
        self.eye.set_visible(is_shown);
        self.views.set_visible(is_shown);
        if is_shown {
            self.views.set_label(&format::short_count(count));
            let label = format::views(count);
            self.views
                .update_property(&[gtk::accessible::Property::Label(&label)]);
        }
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

    let content = gtk::Box::builder().spacing(8).build();
    let avatars = gtk::Box::builder()
        .css_classes(["commenters"])
        .valign(gtk::Align::Center)
        .visible(!comments.repliers.is_empty())
        .build();
    for replier in &comments.repliers {
        let picture = adw::Avatar::new(22, Some(&replier.name), true);
        avatar::bind(&picture, &Rc::new(Cell::new(0)), replier.photo.as_ref());
        avatars.append(&picture);
    }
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
    let dot = gtk::Box::builder()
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
