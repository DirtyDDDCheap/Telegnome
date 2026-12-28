//! Messages that nobody wrote, for trying on a look.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::typed_view::list::TypedListView;
use tdlib_rs::enums::{MessageContent, MessageSender};
use tdlib_rs::types::{FormattedText, MessageSenderUser, MessageText};

use super::{MessageRow, Receipt, Reply};
use crate::components::custom_emoji::Places;
use crate::modules::markup;

pub struct Sample {
    pub text: String,
    pub is_own: bool,
    pub author: String,
    /// Telegram's name color index.
    pub accent: i32,
    /// Answers the sample before it.
    pub is_reply: bool,
}

/// The samples as the chat shows them. Nothing in them can be clicked.
pub struct Samples {
    pub root: gtk::ScrolledWindow,
    list: RefCell<TypedListView<MessageRow, gtk::NoSelection>>,
}

impl Samples {
    pub fn new() -> Self {
        let list = TypedListView::<MessageRow, gtk::NoSelection>::new();
        list.view.add_css_class("messages");
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .can_target(false)
            .can_focus(false)
            .child(&list.view)
            .build();
        Self {
            root,
            list: RefCell::new(list),
        }
    }

    pub fn show(&self, samples: &[Sample]) {
        let mut list = self.list.borrow_mut();
        list.clear();
        let quoted = std::iter::once(None).chain(samples.iter().map(Some));
        let rows = samples.iter().zip(quoted).enumerate();
        list.extend_from_iter(rows.map(|(index, (sample, before))| {
            row(index as i64 + 1, sample, before.filter(|_| sample.is_reply))
        }));
    }
}

pub fn row(id: i64, sample: &Sample, quoted: Option<&Sample>) -> MessageRow {
    let text = FormattedText {
        text: sample.text.clone(),
        entities: Vec::new(),
    };
    let mut row = MessageRow {
        id,
        chat_id: 0,
        is_outgoing: sample.is_own,
        sender_key: i64::from(sample.is_own),
        sender: MessageSender::User(MessageSenderUser { user_id: 0 }),
        author: sample.author.clone(),
        shows_author: !sample.is_own,
        reply: quoted.map(|quoted| Reply {
            chat_id: 0,
            message_id: 0,
            author: quoted.author.clone(),
            sender: None,
            accent: Some(quoted.accent),
            markup: markup::preview(None, &quoted.text),
            places: Places::default(),
            quote: None,
            image: None,
        }),
        forwarded_from: None,
        via_bot: None,
        markup: String::new(),
        plain: String::new(),
        summary: String::new(),
        media: None,
        paid: Vec::new(),
        card: None,
        rich: None,
        link: None,
        album_id: 0,
        album: None,
        is_hidden: false,
        is_notice: false,
        is_text_above: None,
        formatted: None,
        big_emoji: None,
        animated_emoji: None,
        // Noon of a day long ago: only its time shows.
        date_unix: 0,
        scheduled: None,
        day: String::new(),
        time: "12:00".to_owned(),
        effect_id: 0,
        is_edited: false,
        transcript: None,
        is_transcript_open: false,
        is_pinned: false,
        can_pin: false,
        can_reply: false,
        can_forward: false,
        has_link: false,
        can_report: false,
        offers_statistics: Rc::default(),
        receipt: if sample.is_own {
            Receipt::Read
        } else {
            Receipt::None
        },
        starts_unread: false,
        starts_day: false,
        starts_group: true,
        ends_group: true,
        photo: None,
        accent: sample.accent,
        arrived: None,
        reactions: Vec::new(),
        stats: Rc::default(),
        buttons: Rc::default(),
        can_react: false,
        highlight: Rc::default(),
        translation: Rc::default(),
    };
    row.set_content(&MessageContent::MessageText(MessageText {
        text,
        link_preview: None,
        link_preview_options: None,
    }));
    row
}
