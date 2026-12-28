//! Polls, checklists, contacts, calls and what bots offer inside a bubble.

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{CallDiscardReason, MessageContent, PollType};
use tdlib_rs::functions;
use tdlib_rs::types::{Checklist, Contact, MessageCall, Poll};

use super::checklist;
use super::offer::{self, Offer};
use crate::components::new_row::part;
use crate::features::location::{Place, map, snapshot};
use crate::libs::format::format_duration;
use crate::libs::tdlib::{self, fire};
use crate::modules::message_body;

/// Fits the narrowest window.
const CARD_WIDTH: i32 = 256;
/// Leaves room for the avatar and the time in the narrowest window.
const LIST_CARD_WIDTH: i32 = 216;
const MAP_HEIGHT: i32 = 140;

fn card_width() -> i32 {
    if super::IS_LIST.get() {
        LIST_CARD_WIDTH
    } else {
        CARD_WIDTH
    }
}

#[derive(Clone)]
pub enum Card {
    Poll(Box<Poll>),
    Checklist(Box<Checklist>),
    Offer(Box<Offer>),
    Contact(Box<Contact>),
    Place(Box<Place>),
    Call {
        call: MessageCall,
        is_outgoing: bool,
    },
}

impl Card {
    pub fn of(content: &MessageContent, is_outgoing: bool) -> Option<Self> {
        match content {
            MessageContent::MessagePoll(m) => Some(Card::Poll(Box::new(m.poll.clone()))),
            MessageContent::MessageContact(m) => Some(Card::Contact(Box::new(m.contact.clone()))),
            MessageContent::MessageCall(call) => Some(Card::Call {
                call: call.clone(),
                is_outgoing,
            }),
            MessageContent::MessageChecklist(m) => Some(Card::Checklist(Box::new(m.list.clone()))),
            content => Place::of(content)
                .map(|place| Card::Place(Box::new(place)))
                .or_else(|| Offer::of(content).map(|offer| Card::Offer(Box::new(offer)))),
        }
    }

    /// The poll has the user's vote, which they may take back.
    pub fn can_retract_vote(&self) -> bool {
        match self {
            Card::Poll(poll) => {
                !poll.is_closed
                    && poll.allows_revoting
                    && matches!(poll.r#type, PollType::Regular)
                    && poll.options.iter().any(|option| option.is_chosen)
            }
            _ => false,
        }
    }
}

/// Rebuilds the card's widgets: cards are rare, so rows don't keep them for reuse.
pub fn bind(root: &gtk::Box, chat_id: i64, message_id: i64, card: Option<&Card>) {
    while let Some(child) = root.first_child() {
        root.remove(&child);
    }
    root.set_visible(card.is_some());
    // The other cards share a minimum width.
    if matches!(card, Some(Card::Call { .. })) {
        root.add_css_class("call");
    } else {
        root.remove_css_class("call");
    }
    match card {
        Some(Card::Poll(poll)) => fill_poll(root, chat_id, message_id, poll),
        Some(Card::Checklist(list)) => checklist::fill(root, chat_id, message_id, list),
        Some(Card::Offer(offer)) => offer::fill(root, offer, card_width()),
        Some(Card::Contact(contact)) => fill_contact(root, message_id, contact),
        Some(Card::Place(place)) => fill_place(root, chat_id, message_id, place),
        Some(Card::Call { call, is_outgoing }) => fill_call(root, call, *is_outgoing),
        None => {}
    }
}

fn fill_call(root: &gtk::Box, call: &MessageCall, is_outgoing: bool) {
    let never_started = matches!(
        call.discard_reason,
        CallDiscardReason::Missed | CallDiscardReason::Declined
    );
    let icon = gtk::Image::builder()
        .icon_name(if call.is_video {
            "ggram-video-symbolic"
        } else {
            "ggram-calls-symbolic"
        })
        .pixel_size(20)
        .css_classes(["call-icon"])
        .valign(gtk::Align::Center)
        .build();
    if never_started {
        icon.add_css_class("failed");
    }

    let texts = part()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    texts.append(&label(
        &message_body::call_title(call, is_outgoing),
        &["heading"],
    ));
    if call.duration > 0 {
        let duration = format_duration(call.duration);
        texts.append(&label(&duration, &["caption", "numeric", "dim-label"]));
    }
    let line = part().spacing(10).build();
    line.append(&icon);
    line.append(&texts);
    root.append(&line);
}

pub fn set_votes(chat_id: i64, message_id: i64, option_ids: Vec<i32>) {
    fire(functions::set_poll_answer(
        chat_id,
        message_id,
        option_ids,
        tdlib::client_id(),
    ));
}

pub(super) fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(classes.to_vec())
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .build()
}

fn fill_poll(root: &gtk::Box, chat_id: i64, message_id: i64, poll: &Poll) {
    root.append(&label(&poll.question.text, &["heading"]));
    root.append(&label(&poll_kind(poll), &["caption", "dim-label"]));

    let has_voted = poll.options.iter().any(|option| option.is_chosen);
    if has_voted || poll.is_closed {
        fill_results(root, poll);
    } else {
        fill_choices(root, chat_id, message_id, poll);
    }

    let votes = if poll.total_voter_count == 0 {
        gettext("No votes yet")
    } else {
        let count = poll.total_voter_count;
        ngettext("{count} vote", "{count} votes", count as u32)
            .replace("{count}", &count.to_string())
    };
    root.append(&label(&votes, &["caption", "dim-label"]));
}

fn poll_kind(poll: &Poll) -> String {
    let is_quiz = matches!(poll.r#type, PollType::Quiz(_));
    match (poll.is_closed, is_quiz, poll.is_anonymous) {
        (true, _, _) => gettext("Final Results"),
        (_, true, true) => gettext("Anonymous Quiz"),
        (_, true, false) => gettext("Quiz"),
        (_, false, true) => gettext("Anonymous Poll"),
        (_, false, false) => gettext("Public Poll"),
    }
}

fn fill_choices(root: &gtk::Box, chat_id: i64, message_id: i64, poll: &Poll) {
    let takes_many = poll.allows_multiple_answers;
    let mut checks = Vec::new();
    for (index, option) in poll.options.iter().enumerate() {
        let text = label(&option.text.text, &[]);
        if takes_many {
            let check = gtk::CheckButton::builder().child(&text).build();
            root.append(&check);
            checks.push(check);
            continue;
        }

        let button = gtk::Button::builder()
            .child(&text)
            .css_classes(["poll-option"])
            .sensitive(!poll.options.iter().any(|option| option.is_being_chosen))
            .build();
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            set_votes(chat_id, message_id, vec![index as i32]);
        });
        root.append(&button);
    }
    if !takes_many {
        return;
    }

    let vote = gtk::Button::builder()
        .label(gettext("Vote"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    for check in &checks {
        let (vote, all) = (vote.downgrade(), weak(&checks));
        check.connect_toggled(move |_| {
            if let Some(vote) = vote.upgrade() {
                vote.set_sensitive(!picked(&all).is_empty());
            }
        });
    }
    let all = weak(&checks);
    vote.connect_clicked(move |vote| {
        vote.set_sensitive(false);
        set_votes(chat_id, message_id, picked(&all));
    });
    root.append(&vote);
}

fn weak(checks: &[gtk::CheckButton]) -> Vec<glib::WeakRef<gtk::CheckButton>> {
    checks.iter().map(|check| check.downgrade()).collect()
}

fn picked(checks: &[glib::WeakRef<gtk::CheckButton>]) -> Vec<i32> {
    checks
        .iter()
        .enumerate()
        .filter(|(_, check)| check.upgrade().is_some_and(|check| check.is_active()))
        .map(|(index, _)| index as i32)
        .collect()
}

fn fill_results(root: &gtk::Box, poll: &Poll) {
    let correct = match &poll.r#type {
        PollType::Quiz(quiz) => Some(&quiz.correct_option_ids),
        PollType::Regular => None,
    };
    for (index, option) in poll.options.iter().enumerate() {
        let is_correct = correct.is_some_and(|ids| ids.contains(&(index as i32)));
        let is_wrong = correct.is_some() && option.is_chosen && !is_correct;

        let line = part().spacing(8).build();
        let percent = gtk::Label::builder()
            .label(format!("{}%", option.vote_percentage))
            .css_classes(["numeric", "caption-heading"])
            .width_chars(4)
            .xalign(0.0)
            .valign(gtk::Align::Start)
            .build();
        let text = label(&option.text.text, &[]);
        text.set_hexpand(true);
        line.append(&percent);
        line.append(&text);
        if option.is_chosen || is_correct {
            let mark = gtk::Image::builder()
                .icon_name(if is_wrong {
                    "ggram-close-symbolic"
                } else {
                    "ggram-check-symbolic"
                })
                .pixel_size(16)
                .valign(gtk::Align::Start)
                .build();
            mark.set_tooltip_text(Some(&match (is_wrong, option.is_chosen) {
                (true, _) => gettext("Your answer is wrong"),
                (_, true) => gettext("Your answer"),
                (_, false) => gettext("Right answer"),
            }));
            line.append(&mark);
        }

        let bar = gtk::ProgressBar::builder()
            .fraction(f64::from(option.vote_percentage) / 100.0)
            .build();
        if is_wrong {
            bar.add_css_class("error");
        }
        let item = part()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .width_request(card_width())
            .build();
        item.append(&line);
        item.append(&bar);
        root.append(&item);
    }

    if let PollType::Quiz(quiz) = &poll.r#type
        && !quiz.explanation.text.is_empty()
    {
        root.append(&label(&quiz.explanation.text, &["dim-label"]));
    }
}

fn fill_place(root: &gtk::Box, chat_id: i64, message_id: i64, place: &Place) {
    let size = (card_width(), MAP_HEIGHT);
    let picture = gtk::Picture::builder()
        .can_shrink(false)
        .css_classes(["map-snapshot"])
        .overflow(gtk::Overflow::Hidden)
        .build();
    snapshot::show(&picture, &place.location, size, chat_id);
    let map = gtk::Overlay::builder().child(&picture).build();
    map.add_overlay(&map::pin());

    let content = part()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .build();
    content.append(&map);
    if !place.title.is_empty() {
        content.append(&label(&place.title, &["heading"]));
    }
    if !place.address.is_empty() {
        content.append(&label(&place.address, &["dim-label"]));
    }
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "place-button"])
        .halign(gtk::Align::Start)
        .action_target(&message_id.to_variant())
        .action_name("msg.place")
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Show Location on a Map",
    ))]);
    root.append(&button);
}

fn fill_contact(root: &gtk::Box, message_id: i64, contact: &Contact) {
    let name = format!("{} {}", contact.first_name, contact.last_name);
    let name = name.trim();
    let names = part()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    names.append(&label(name, &["heading"]));
    // Telegram gives the number with or without its plus sign.
    let number = contact.phone_number.trim_start_matches('+');
    if !number.is_empty() {
        let number = label(&format!("+{number}"), &["numeric", "dim-label"]);
        number.set_selectable(true);
        names.append(&number);
    }
    let line = part().spacing(10).build();
    line.append(&adw::Avatar::new(44, Some(name), true));
    line.append(&names);
    root.append(&line);

    if contact.user_id != 0 {
        let button = gtk::Button::builder()
            .label(gettext("View Profile"))
            .action_name("msg.contact")
            .action_target(&message_id.to_variant())
            .build();
        root.append(&button);
    }
}
