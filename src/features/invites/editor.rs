//! The page that makes or changes a link.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{ChatInviteLink as Answer, MessageSchedulingState};
use tdlib_rs::functions;
use tdlib_rs::types::{ChatInviteLink, MessageSchedulingStateSendAtDate};

use super::now;
use crate::features::members::Frame;
use crate::features::schedule::{self, Purpose, Question};
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};

const HOUR: i32 = 60 * 60;
const TERMS: [i32; 3] = [HOUR, 24 * HOUR, 7 * 24 * HOUR];
/// Telegram takes no more than this.
const MOST_USERS: f64 = 99_999.0;
const NAME_MAX: i32 = 32;

struct Form {
    name: adw::EntryRow,
    asks: adw::SwitchRow,
    expiry: adw::ActionRow,
    /// 0 for a link that doesn't expire.
    expires: Cell<i32>,
    has_limit: adw::ExpanderRow,
    limit: adw::SpinRow,
}

/// `on_saved` gets whether the link is new, and the link.
pub(super) fn open(
    frame: &Frame,
    link: Option<ChatInviteLink>,
    on_saved: impl Fn(bool, ChatInviteLink) + 'static,
) {
    let is_new = link.is_none();
    let start = link.clone().unwrap_or_default();
    let (title, action) = if is_new {
        (gettext("New Link"), gettext("Create"))
    } else {
        (gettext("Edit Link"), gettext("Save"))
    };
    let save = gtk::Button::builder()
        .label(action)
        .css_classes(["suggested-action"])
        .build();
    let form = Rc::new(Form::new(&start));
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&form.page()));
    let page = adw::NavigationPage::new(&view, &title);

    let (frame, shown) = (frame.clone(), frame.clone());
    let on_saved = Rc::new(on_saved);
    save.connect_clicked(move |save| {
        save.set_sensitive(false);
        let (frame, form, save) = (frame.clone(), form.clone(), save.clone());
        let (link, on_saved) = (link.clone(), on_saved.clone());
        relm4::spawn_local(async move {
            match form.send(frame.group.chat_id, link).await {
                Ok(link) => {
                    if let Some(navigation) = frame.navigation() {
                        navigation.pop();
                    }
                    on_saved(is_new, link);
                }
                Err(error) => {
                    save.set_sensitive(true);
                    frame.toast(&error.to_string());
                }
            }
        });
    });
    shown.push(&page);
}

impl Form {
    fn new(link: &ChatInviteLink) -> Self {
        let limit = adw::SpinRow::with_range(1.0, MOST_USERS, 1.0);
        limit.set_title(&gettext("Number of Users"));
        limit.set_value(f64::from(link.member_limit.max(1)));
        let has_limit = adw::ExpanderRow::builder()
            .title(gettext("Limit by Number of Users"))
            .subtitle(gettext(
                "You can make the link work only for a certain number of users.",
            ))
            .show_enable_switch(true)
            .enable_expansion(link.member_limit != 0)
            .expanded(link.member_limit != 0)
            .build();
        has_limit.add_row(&limit);
        let form = Self {
            name: adw::EntryRow::builder()
                .title(gettext("Link Name (Optional)"))
                .text(&link.name)
                .max_length(NAME_MAX)
                .build(),
            asks: adw::SwitchRow::builder()
                .title(gettext("Request Admin Approval"))
                .subtitle(gettext(
                    "Turn this on if you want users to join only after they are approved by an admin.",
                ))
                .active(link.creates_join_request)
                .build(),
            expiry: adw::ActionRow::builder()
                .title(gettext("Expiry Date"))
                .build(),
            expires: Cell::new(link.expiration_date),
            has_limit,
            limit,
        };
        // Telegram counts either the people an admin let in or those who come by themselves.
        form.has_limit.set_visible(!link.creates_join_request);
        let shown = form.has_limit.clone();
        form.asks
            .connect_active_notify(move |asks| shown.set_visible(!asks.is_active()));
        form.show_expiry();
        form
    }

    fn page(self: &Rc<Self>) -> adw::PreferencesPage {
        let name = adw::PreferencesGroup::builder()
            .description(gettext("Only admins will see this name."))
            .build();
        name.add(&self.name);

        let asks = adw::PreferencesGroup::new();
        asks.add(&self.asks);

        let time = adw::PreferencesGroup::builder()
            .title(gettext("Limit by Time Period"))
            .description(gettext(
                "You can make the link expire after a certain time.",
            ))
            .build();
        time.add(&self.expiry);
        time.add(&self.terms());

        let count = adw::PreferencesGroup::new();
        count.add(&self.has_limit);

        let page = adw::PreferencesPage::new();
        for group in [&name, &asks, &time, &count] {
            page.add(group);
        }
        page
    }

    /// The usual terms, and a calendar for any other.
    fn terms(self: &Rc<Self>) -> adw::PreferencesRow {
        let buttons = adw::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(12)
            .margin_end(12)
            .build();
        let labels = [gettext("1 hour"), gettext("1 day"), gettext("1 week")];
        for (label, term) in labels.iter().zip(TERMS) {
            let form = Rc::downgrade(self);
            buttons.append(&small_button(label, move |_| {
                if let Some(form) = form.upgrade() {
                    form.set_expiry(now() + term);
                }
            }));
        }
        let form = Rc::downgrade(self);
        buttons.append(&small_button(&gettext("Never"), move |_| {
            if let Some(form) = form.upgrade() {
                form.set_expiry(0);
            }
        }));
        let form = Rc::downgrade(self);
        buttons.append(&small_button(&gettext("Other…"), move |button| {
            if let Some(form) = form.upgrade() {
                form.pick_expiry(button);
            }
        }));
        adw::PreferencesRow::builder()
            .activatable(false)
            .focusable(false)
            .child(&buttons)
            .build()
    }

    fn pick_expiry(self: &Rc<Self>, parent: &gtk::Button) {
        let question = Question {
            purpose: Purpose::Expiry,
            current: (self.expires.get() > now()).then(|| {
                MessageSchedulingState::SendAtDate(MessageSchedulingStateSendAtDate {
                    send_date: self.expires.get(),
                    repeat_period: 0,
                })
            }),
            ..Question::default()
        };
        let form = Rc::downgrade(self);
        schedule::present(parent, question, move |picked| {
            if let Some(form) = form.upgrade() {
                form.set_expiry(schedule::send_date(&picked));
            }
        });
    }

    fn set_expiry(&self, date: i32) {
        self.expires.set(date);
        self.show_expiry();
    }

    fn show_expiry(&self) {
        let date = self.expires.get();
        self.expiry.set_subtitle(&if date == 0 {
            gettext("Never")
        } else {
            format!(
                "{}, {}",
                format::format_day(date),
                format::format_time(date)
            )
        });
    }

    async fn send(
        &self,
        chat_id: i64,
        link: Option<ChatInviteLink>,
    ) -> Result<ChatInviteLink, TdError> {
        let name = self.name.text().trim().to_owned();
        let asks = self.asks.is_active();
        let limit = if self.has_limit.enables_expansion() && !asks {
            self.limit.value() as i32
        } else {
            0
        };
        let expires = self.expires.get();
        let Answer::ChatInviteLink(link) = match link {
            Some(link) => {
                let request = functions::edit_chat_invite_link(
                    chat_id,
                    link.invite_link,
                    name,
                    expires,
                    limit,
                    asks,
                    client_id(),
                );
                call(request).await?
            }
            None => {
                let request = functions::create_chat_invite_link(
                    chat_id,
                    name,
                    expires,
                    limit,
                    asks,
                    client_id(),
                );
                call(request).await?
            }
        };
        Ok(link)
    }
}

fn small_button(label: &str, on_press: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.connect_clicked(on_press);
    button
}
