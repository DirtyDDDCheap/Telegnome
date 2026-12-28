//! Messages that go out later: picking the time, and how it reads in the chat.

use std::rc::Rc;

use gettextrs::{gettext, pgettext};
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::MessageSchedulingState;
use tdlib_rs::types::MessageSchedulingStateSendAtDate;

use crate::libs::{format, tdlib};

const DAY: i32 = 86_400;
/// The only periods Telegram takes, in seconds.
const PERIODS: [i32; 8] = [
    0,
    DAY,
    7 * DAY,
    14 * DAY,
    30 * DAY,
    91 * DAY,
    182 * DAY,
    365 * DAY,
];
/// The offered time: a little later than now, on a round minute.
const HEAD_START: i32 = 10 * 60;
const ROUND_TO: i32 = 5 * 60;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Message,
    /// A message in Saved Messages.
    Reminder,
    /// The end of an invite link.
    Expiry,
    /// A chat stays silent until then.
    Mute,
}

impl Purpose {
    fn is_message(self) -> bool {
        matches!(self, Self::Message | Self::Reminder)
    }

    pub fn of_message(is_reminder: bool) -> Self {
        if is_reminder {
            Self::Reminder
        } else {
            Self::Message
        }
    }
}

#[derive(Clone, Default)]
pub struct Question {
    pub purpose: Purpose,
    /// The other person's online status is known.
    pub can_wait_online: bool,
    /// What a scheduled message has now.
    pub current: Option<MessageSchedulingState>,
}

/// The send button is outside: it holds the form, whose widgets hold it only weakly.
struct Form {
    calendar: gtk::Calendar,
    hours: gtk::SpinButton,
    minutes: gtk::SpinButton,
    /// Shown for a clock with 12 hours; pressed after noon.
    is_pm: gtk::ToggleButton,
    repeat: adw::ComboRow,
    send: glib::WeakRef<gtk::Button>,
    purpose: Purpose,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    question: Question,
    on_pick: impl Fn(MessageSchedulingState) + 'static,
) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    relm4::spawn_local(async move {
        // Telegram repeats messages only for Premium accounts. Asked first: a dialog doesn't
        // grow for a row that appears later.
        let can_repeat =
            question.purpose.is_message() && tdlib::option_bool("is_premium").await == Some(true);
        show(&parent, &question, can_repeat, on_pick);
    });
}

fn show(
    parent: &gtk::Widget,
    question: &Question,
    can_repeat: bool,
    on_pick: impl Fn(MessageSchedulingState) + 'static,
) {
    let (date, period) = match &question.current {
        Some(MessageSchedulingState::SendAtDate(at)) => (at.send_date, at.repeat_period),
        _ => (((now() + HEAD_START) / ROUND_TO + 1) * ROUND_TO, 0),
    };
    let start =
        glib::DateTime::from_unix_local(date.into()).or_else(|_| glib::DateTime::now_local());
    let Ok(start) = start else {
        return;
    };

    let title = match question.purpose {
        Purpose::Message => gettext("Schedule Message"),
        Purpose::Reminder => gettext("Set a Reminder"),
        Purpose::Expiry => gettext("Expiry Date"),
        Purpose::Mute => gettext("Mute"),
    };
    let send = gtk::Button::builder()
        .css_classes(["pill", "suggested-action"])
        .halign(gtk::Align::Center)
        .build();
    let form = Rc::new(Form::new(&start, period, &send, question.purpose));
    form.repeat.set_visible(can_repeat || period != 0);

    let time = gtk::Box::builder()
        .spacing(6)
        .valign(gtk::Align::Center)
        .build();
    time.append(&form.hours);
    time.append(&gtk::Label::new(Some(":")));
    time.append(&form.minutes);
    time.append(&form.is_pm);
    let time_row = adw::ActionRow::builder().title(gettext("Time")).build();
    time_row.add_suffix(&time);
    let options = adw::PreferencesGroup::new();
    options.add(&time_row);
    options.add(&form.repeat);

    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(6)
        .margin_bottom(24)
        .margin_start(18)
        .margin_end(18)
        .css_classes(["schedule-form"])
        .build();
    page.append(&form.calendar);
    page.append(&options);
    page.append(&send);
    let online = gtk::Button::builder()
        .label(gettext("Send When Online"))
        .css_classes(["pill"])
        .halign(gtk::Align::Center)
        .visible(question.can_wait_online)
        .build();
    page.append(&online);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&page)
            .build(),
    ));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(400)
        .child(&toolbar)
        .default_widget(&send)
        .focus_widget(&form.hours)
        .build();

    let on_pick = Rc::new(on_pick);
    let (pick, window) = (on_pick.clone(), dialog.downgrade());
    online.connect_clicked(move |_| {
        close(&window);
        pick(MessageSchedulingState::SendWhenOnline);
    });
    let (window, chosen) = (dialog.downgrade(), form.clone());
    send.connect_clicked(move |_| {
        if let Some(send_date) = chosen.date() {
            close(&window);
            on_pick(MessageSchedulingState::SendAtDate(
                MessageSchedulingStateSendAtDate {
                    send_date,
                    repeat_period: chosen.period(),
                },
            ));
        }
    });

    form.follow_changes();
    form.update();
    dialog.present(Some(parent));
}

fn close(dialog: &glib::WeakRef<adw::Dialog>) {
    if let Some(dialog) = dialog.upgrade() {
        dialog.close();
    }
}

impl Form {
    fn new(start: &glib::DateTime, period: i32, send: &gtk::Button, purpose: Purpose) -> Self {
        let calendar = gtk::Calendar::new();
        calendar.set_date(start);
        let titles = period_titles();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let selected = PERIODS.iter().position(|&known| known == period);
        let repeat = adw::ComboRow::builder()
            .title(gettext("Repeat"))
            .model(&gtk::StringList::new(&titles))
            .selected(
                selected
                    .and_then(|i| u32::try_from(i).ok())
                    .unwrap_or_default(),
            )
            .build();
        let (on_face, after_noon) = format::to_12_hours(start.hour());
        let hours = if format::has_12_hours() {
            digits((1, 12), on_face, &gettext("Hours"))
        } else {
            digits((0, 23), start.hour(), &gettext("Hours"))
        };
        let is_pm = gtk::ToggleButton::builder()
            .active(after_noon)
            .visible(format::has_12_hours())
            .css_classes(["half-day"])
            .build();
        Self {
            calendar,
            hours,
            minutes: digits((0, 59), start.minute(), &gettext("Minutes")),
            is_pm,
            repeat,
            send: send.downgrade(),
            purpose,
        }
    }

    fn follow_changes(self: &Rc<Self>) {
        let update = {
            let form = Rc::downgrade(self);
            move || {
                if let Some(form) = form.upgrade() {
                    form.update();
                }
            }
        };
        for digits in [&self.hours, &self.minutes] {
            let update = update.clone();
            digits.connect_value_changed(move |_| update());
        }
        self.is_pm.connect_toggled({
            let update = update.clone();
            move |_| update()
        });
        // Turning a page of the calendar changes the date too.
        self.calendar
            .connect_notify_local(None, move |_, _| update());
    }

    /// `None` for a time that has passed.
    fn date(&self) -> Option<i32> {
        let (year, month, day) = self.calendar.date().ymd();
        let minute = self.minutes.value_as_int();
        let hour = match self.hours.value_as_int() {
            on_face if format::has_12_hours() => {
                format::from_12_hours(on_face, self.is_pm.is_active())
            }
            hour => hour,
        };
        let date = glib::DateTime::from_local(year, month, day, hour, minute, 0.0).ok()?;
        i32::try_from(date.to_unix())
            .ok()
            .filter(|&date| date > now())
    }

    fn period(&self) -> i32 {
        PERIODS
            .get(self.repeat.selected() as usize)
            .copied()
            .unwrap_or_default()
    }

    fn update(&self) {
        self.is_pm
            .set_label(if self.is_pm.is_active() { "PM" } else { "AM" });
        let Some(send) = self.send.upgrade() else {
            return;
        };
        let date = self.date();
        send.set_sensitive(date.is_some());
        send.set_label(&match date {
            Some(_) if self.purpose == Purpose::Expiry => gettext("Set"),
            Some(_) if self.purpose == Purpose::Mute => pgettext("Profile button", "Mute"),
            Some(date) => send_label(date),
            None => gettext("This time has passed"),
        });
    }
}

fn digits((first, last): (i32, i32), value: i32, label: &str) -> gtk::SpinButton {
    let digits = gtk::SpinButton::with_range(first.into(), last.into(), 1.0);
    digits.set_wrap(true);
    digits.set_width_chars(2);
    digits.set_numeric(true);
    digits.update_property(&[gtk::accessible::Property::Label(label)]);
    // "2:05 PM", but "02:05" with 24 hours.
    let width = if first == 0 { 2 } else { 1 };
    digits.connect_output(move |digits| {
        digits.set_text(&format!("{:0width$}", digits.value_as_int()));
        glib::Propagation::Stop
    });
    digits.set_value(value.into());
    // Midnight is the value it has from the start, which isn't written out by itself.
    digits.update();
    digits
}

fn period_titles() -> [String; 8] {
    [
        gettext("Never"),
        gettext("Every Day"),
        gettext("Every Week"),
        gettext("Every Two Weeks"),
        gettext("Every Month"),
        gettext("Every Three Months"),
        gettext("Every Six Months"),
        gettext("Every Year"),
    ]
}

fn now() -> i32 {
    glib::DateTime::now_utc().map_or(0, |now| i32::try_from(now.to_unix()).unwrap_or(i32::MAX))
}

fn send_label(date: i32) -> String {
    let time = format::format_time(date);
    if format::is_today(date) {
        gettext("Send today at {time}").replace("{time}", &time)
    } else {
        gettext("Send on {date} at {time}")
            .replace("{date}", &format::format_day(date))
            .replace("{time}", &time)
    }
}

/// When the message goes out, 0 while nobody knows.
pub fn send_date(state: &MessageSchedulingState) -> i32 {
    match state {
        MessageSchedulingState::SendAtDate(at) => at.send_date,
        MessageSchedulingState::SendWhenVideoProcessed(at) => at.send_date,
        MessageSchedulingState::SendWhenOnline => 0,
    }
}

/// The separator above the messages of a day.
pub fn day_label(state: &MessageSchedulingState) -> String {
    match send_date(state) {
        0 => gettext("Scheduled until online"),
        date if format::is_today(date) => gettext("Scheduled for today"),
        date => gettext("Scheduled for {date}").replace("{date}", &format::format_day(date)),
    }
}

/// "15:00", or "Every Day, 15:00".
pub fn time_label(state: &MessageSchedulingState) -> String {
    let date = send_date(state);
    if date == 0 {
        return String::new();
    }
    let time = format::format_time(date);
    let period = match state {
        MessageSchedulingState::SendAtDate(at) => at.repeat_period,
        _ => 0,
    };
    let title = PERIODS
        .iter()
        .zip(period_titles())
        .find(|(known, _)| period != 0 && **known == period);
    title.map_or_else(|| time.clone(), |(_, title)| format!("{title}, {time}"))
}
