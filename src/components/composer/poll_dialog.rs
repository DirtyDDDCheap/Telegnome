//! The dialog that puts a new poll together.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::components::widgets::KEEP_OPEN_CLASS;
use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{InputMessageContent, InputPollType};
use tdlib_rs::types::{
    FormattedText, InputMessagePoll, InputPollOption, InputPollTypeQuiz, InputPollTypeRegular,
};

const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 10;
const QUESTION_MAX: usize = 255;
const OPTION_MAX: usize = 100;
const EXPLANATION_MAX: usize = 200;

struct Answer {
    row: adw::EntryRow,
    /// Marks the right answer of a quiz.
    correct: gtk::CheckButton,
}

struct PollDialog {
    dialog: glib::WeakRef<adw::Dialog>,
    question: adw::EntryRow,
    answers: RefCell<Vec<Answer>>,
    group: adw::PreferencesGroup,
    anonymous: adw::SwitchRow,
    multiple: adw::SwitchRow,
    quiz: adw::SwitchRow,
    explanation: adw::EntryRow,
    send: gtk::Button,
    is_channel: bool,
    /// A new empty row follows the last filled one.
    is_updating: Cell<bool>,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    is_channel: bool,
    on_send: impl Fn(InputMessageContent) + 'static,
) {
    let switch = |title: String, is_active: bool| {
        adw::SwitchRow::builder()
            .title(title)
            .active(is_active)
            .build()
    };
    let send = gtk::Button::builder()
        .label(gettext("Send"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&send);

    let dialog = adw::Dialog::builder()
        .title(gettext("New Poll"))
        .content_width(420)
        .content_height(560)
        .build();
    dialog.add_css_class(KEEP_OPEN_CLASS);
    let poll = Rc::new(PollDialog {
        dialog: dialog.downgrade(),
        question: adw::EntryRow::builder()
            .title(gettext("Ask a Question"))
            .build(),
        answers: RefCell::default(),
        group: adw::PreferencesGroup::builder()
            .title(gettext("Answers"))
            .build(),
        anonymous: switch(gettext("Anonymous Voting"), true),
        multiple: switch(gettext("Multiple Answers"), false),
        quiz: switch(gettext("Quiz Mode"), false),
        explanation: adw::EntryRow::builder()
            .title(gettext("Explanation (Optional)"))
            .visible(false)
            .build(),
        send,
        is_channel,
        is_updating: Cell::new(false),
    });

    let question = adw::PreferencesGroup::new();
    question.add(&poll.question);
    let settings = adw::PreferencesGroup::builder()
        .title(gettext("Settings"))
        .build();
    // Channels take anonymous polls only.
    poll.anonymous.set_visible(!is_channel);
    poll.quiz
        .set_subtitle(&gettext("One answer is right, and votes can't be changed"));
    settings.add(&poll.anonymous);
    settings.add(&poll.multiple);
    settings.add(&poll.quiz);
    settings.add(&poll.explanation);

    let page = adw::PreferencesPage::new();
    page.add(&question);
    page.add(&poll.group);
    page.add(&settings);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    dialog.set_child(Some(&view));

    for _ in 0..MIN_OPTIONS {
        poll.add_answer();
    }
    poll.connect(on_send);
    dialog.present(Some(parent));
    poll.question.grab_focus();
}

impl PollDialog {
    /// The widgets' handlers hold the poll weakly; the dialog keeps it until it closes.
    fn connect(self: &Rc<Self>, on_send: impl Fn(InputMessageContent) + 'static) {
        let poll = Rc::downgrade(self);
        let refresh = move || {
            if let Some(poll) = poll.upgrade() {
                poll.refresh();
            }
        };
        self.question.connect_changed({
            let refresh = refresh.clone();
            move |_| refresh()
        });
        self.explanation.connect_changed({
            let refresh = refresh.clone();
            move |_| refresh()
        });

        // A quiz has one right answer, so it can't take several.
        let multiple = self.multiple.downgrade();
        self.quiz.connect_active_notify({
            let refresh = refresh.clone();
            move |quiz| {
                if let Some(multiple) = multiple.upgrade().filter(|_| quiz.is_active()) {
                    multiple.set_active(false);
                }
                refresh();
            }
        });
        let quiz = self.quiz.downgrade();
        self.multiple.connect_active_notify(move |multiple| {
            if let Some(quiz) = quiz.upgrade().filter(|_| multiple.is_active()) {
                quiz.set_active(false);
            }
        });

        let poll = Rc::downgrade(self);
        self.send.connect_clicked(move |_| {
            let Some(poll) = poll.upgrade() else {
                return;
            };
            if let Some(content) = poll.content() {
                on_send(content);
                if let Some(dialog) = poll.dialog.upgrade() {
                    dialog.force_close();
                }
            }
        });

        let Some(dialog) = self.dialog.upgrade() else {
            return;
        };
        dialog.connect_close_attempt(|dialog| {
            let discarding = dialog.clone();
            crate::components::widgets::confirm(
                dialog,
                &gettext("Discard Poll?"),
                &gettext("What you typed will be lost"),
                &gettext("_Discard"),
                move || {
                    discarding.force_close();
                },
            );
        });
        let owned = RefCell::new(Some(self.clone()));
        dialog.connect_closed(move |_| drop(owned.take()));
    }

    fn add_answer(self: &Rc<Self>) {
        let mut answers = self.answers.borrow_mut();
        let correct = gtk::CheckButton::builder()
            .valign(gtk::Align::Center)
            .tooltip_text(gettext("Right Answer"))
            .visible(self.quiz.is_active())
            .build();
        correct.set_group(answers.first().map(|first| &first.correct));
        let row = adw::EntryRow::builder()
            .title(gettext("Answer {number}").replace("{number}", &(answers.len() + 1).to_string()))
            .build();
        row.add_prefix(&correct);
        // The place for prefixes takes room even when the button is hidden.
        if let Some(prefixes) = correct.parent() {
            correct
                .bind_property("visible", &prefixes, "visible")
                .sync_create()
                .build();
        }
        self.group.add(&row);

        let poll = Rc::downgrade(self);
        row.connect_changed(move |_| {
            if let Some(poll) = poll.upgrade() {
                poll.refresh();
            }
        });
        let poll = Rc::downgrade(self);
        correct.connect_toggled(move |_| {
            if let Some(poll) = poll.upgrade() {
                poll.refresh();
            }
        });
        answers.push(Answer { row, correct });
    }

    fn refresh(self: &Rc<Self>) {
        if self.is_updating.replace(true) {
            return;
        }
        let needs_row = {
            let answers = self.answers.borrow();
            answers.len() < MAX_OPTIONS
                && answers
                    .iter()
                    .all(|answer| !text_of(&answer.row).is_empty())
        };
        if needs_row {
            self.add_answer();
        }
        let is_quiz = self.quiz.is_active();
        for answer in &*self.answers.borrow() {
            answer.correct.set_visible(is_quiz);
            mark_length(&answer.row, OPTION_MAX);
        }
        self.explanation.set_visible(is_quiz);
        mark_length(&self.question, QUESTION_MAX);
        mark_length(&self.explanation, EXPLANATION_MAX);

        let is_empty = text_of(&self.question).is_empty()
            && self
                .answers
                .borrow()
                .iter()
                .all(|answer| text_of(&answer.row).is_empty());
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.set_can_close(is_empty);
        }
        self.send.set_sensitive(self.content().is_some());
        self.is_updating.set(false);
    }

    /// The poll, once it is complete and within Telegram's limits.
    fn content(&self) -> Option<InputMessageContent> {
        let answers = self.answers.borrow();
        let filled: Vec<(&Answer, String)> = answers
            .iter()
            .map(|answer| (answer, text_of(&answer.row)))
            .filter(|(_, text)| !text.is_empty())
            .collect();
        let question = text_of(&self.question);
        let explanation = text_of(&self.explanation);
        let fits = |text: &str, max: usize| text.chars().count() <= max;
        if question.is_empty()
            || filled.len() < MIN_OPTIONS
            || !fits(&question, QUESTION_MAX)
            || !filled.iter().all(|(_, text)| fits(text, OPTION_MAX))
        {
            return None;
        }

        let r#type = if self.quiz.is_active() {
            if !fits(&explanation, EXPLANATION_MAX) {
                return None;
            }
            let correct = filled
                .iter()
                .position(|(answer, _)| answer.correct.is_active())?;
            InputPollType::Quiz(InputPollTypeQuiz {
                correct_option_ids: vec![correct as i32],
                explanation: plain(explanation),
                explanation_media: None,
            })
        } else {
            InputPollType::Regular(InputPollTypeRegular {
                allow_adding_options: false,
            })
        };
        Some(InputMessageContent::InputMessagePoll(InputMessagePoll {
            question: plain(question),
            options: filled
                .into_iter()
                .map(|(_, text)| InputPollOption {
                    text: plain(text),
                    media: None,
                })
                .collect(),
            description: None,
            media: None,
            is_anonymous: self.is_channel || self.anonymous.is_active(),
            allows_multiple_answers: !self.quiz.is_active() && self.multiple.is_active(),
            allows_revoting: !self.quiz.is_active(),
            members_only: false,
            country_codes: Vec::new(),
            shuffle_options: false,
            hide_results_until_closes: false,
            open_period: 0,
            close_date: 0,
            r#type,
        }))
    }
}

fn text_of(row: &adw::EntryRow) -> String {
    row.text().trim().to_owned()
}

fn mark_length(row: &adw::EntryRow, max: usize) {
    if text_of(row).chars().count() > max {
        row.add_css_class("error");
    } else {
        row.remove_css_class("error");
    }
}

fn plain(text: String) -> FormattedText {
    FormattedText {
        text,
        entities: Vec::new(),
    }
}
