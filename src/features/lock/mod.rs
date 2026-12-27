//! The passcode lock: a screen over the whole window until the passcode is typed.

mod passcode;
mod settings;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{adw, gtk};

use crate::components::widgets::KEEP_OPEN_CLASS;

pub use passcode::{is_set, remove as forget_passcode};
pub use settings::page as settings_page;

/// As large as the window allows.
const FILLING: i32 = 10_000;
const FORM_WIDTH: i32 = 280;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Unlocked,
    /// The passcode is forgotten.
    LogOut,
}

thread_local! {
    static SCREEN: RefCell<Option<adw::Dialog>> = const { RefCell::new(None) };
    /// When the user last did something in the window.
    static LAST_SEEN: Cell<SystemTime> = const { Cell::new(SystemTime::UNIX_EPOCH) };
    /// After how many seconds the app locks; 0 for never. Every event asks for it.
    static LIMIT: Cell<u64> = const { Cell::new(0) };
    static TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static ON_AWAY: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn is_locked() -> bool {
    SCREEN.with_borrow(Option::is_some)
}

pub fn lock(window: &adw::ApplicationWindow, on_event: impl Fn(Event) + 'static) {
    if is_locked() || !passcode::is_set() {
        return;
    }
    let screen = screen(on_event);
    SCREEN.replace(Some(screen.clone()));
    show_what_is_behind(window, false);
    allow_actions(window, false);
    screen.present(Some(window));
}

pub fn unlock(window: &adw::ApplicationWindow) {
    let Some(screen) = SCREEN.take() else {
        return;
    };
    screen.force_close();
    show_what_is_behind(window, true);
    allow_actions(window, true);
    note_presence();
    schedule();
}

/// Dialogs stay open behind the lock: something may be typed in them.
fn show_what_is_behind(window: &adw::ApplicationWindow, is_shown: bool) {
    let opacity = if is_shown { 1.0 } else { 0.0 };
    if let Some(content) = window.content() {
        content.set_opacity(opacity);
    }
    for dialog in window.dialogs().iter::<adw::Dialog>().flatten() {
        dialog.set_opacity(opacity);
    }
}

fn allow_actions(window: &adw::ApplicationWindow, are_allowed: bool) {
    for name in window.list_actions().iter().filter(|name| **name != "quit") {
        if let Some(action) = window
            .lookup_action(name)
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(are_allowed);
        }
    }
}

fn screen(on_event: impl Fn(Event) + 'static) -> adw::Dialog {
    let entry = gtk::PasswordEntry::builder()
        .placeholder_text(gettext("Enter your passcode"))
        .show_peek_icon(true)
        .build();
    let error = gtk::Label::builder()
        .css_classes(["error", "caption"])
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    let unlock = gtk::Button::builder()
        .label(gettext("Unlock"))
        .css_classes(["suggested-action", "pill"])
        .halign(gtk::Align::Center)
        .build();
    let log_out = gtk::Button::builder()
        .label(gettext("Forgot the Passcode?"))
        .css_classes(["flat"])
        .halign(gtk::Align::Center)
        .build();

    let form = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .width_request(FORM_WIDTH)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .vexpand(true)
        .build();
    let icon = gtk::Image::builder()
        .icon_name("ggram-lock-symbolic")
        .pixel_size(32)
        .halign(gtk::Align::Center)
        .css_classes(["lock-icon"])
        .build();
    let title = gtk::Label::builder()
        .label(gettext("Telegnome Is Locked"))
        .css_classes(["title-2"])
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    form.append(&icon);
    form.append(&title);
    form.append(&entry);
    form.append(&error);
    form.append(&unlock);
    form.append(&log_out);

    let controls = gtk::CenterBox::builder()
        .start_widget(&gtk::WindowControls::new(gtk::PackType::Start))
        .end_widget(&gtk::WindowControls::new(gtk::PackType::End))
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&controls);
    content.append(&form);

    let dialog = adw::Dialog::builder()
        .title(gettext("Telegnome Is Locked"))
        .child(&gtk::WindowHandle::builder().child(&content).build())
        .content_width(FILLING)
        .content_height(FILLING)
        .presentation_mode(adw::DialogPresentationMode::Floating)
        .can_close(false)
        .focus_widget(&entry)
        .css_classes(["lock-screen", KEEP_OPEN_CLASS])
        .build();

    let on_event = Rc::new(on_event);
    let (typed, button, event) = (entry.clone(), unlock.clone(), on_event.clone());
    let check = move || {
        let (entry, button, error, event) =
            (typed.clone(), button.clone(), error.clone(), event.clone());
        if !button.is_sensitive() {
            return;
        }
        button.set_sensitive(false);
        relm4::spawn_local(async move {
            let fits = passcode::fits(entry.text().into()).await;
            button.set_sensitive(true);
            entry.set_text("");
            if fits {
                error.set_label("");
                event(Event::Unlocked);
            } else {
                error.set_label(&gettext("Invalid passcode"));
                entry.grab_focus();
            }
        });
    };
    let press = check.clone();
    unlock.connect_clicked(move |_| press());
    entry.connect_activate(move |_| check());
    log_out.connect_clicked(move |button| ask_to_log_out(button, on_event.clone()));
    dialog
}

fn ask_to_log_out(parent: &gtk::Button, on_event: Rc<impl Fn(Event) + 'static>) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Log Out?")),
        Some(&gettext(
            "Without the passcode the only way in is to log out of all accounts and to log in again. Your chats stay in the Telegram cloud.",
        )),
    );
    dialog.add_responses(&[
        ("cancel", &gettext("_Cancel")),
        ("log-out", &gettext("_Log Out")),
    ]);
    dialog.set_response_appearance("log-out", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("log-out"), move |_, _| on_event(Event::LogOut));
    dialog.present(Some(parent));
}

/// Calls `on_away` when nobody used the window for as long as the user has chosen.
pub fn watch_presence(window: &adw::ApplicationWindow, on_away: impl Fn() + Clone + 'static) {
    note_presence();
    let events = gtk::EventControllerLegacy::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let lock = on_away.clone();
    events.connect_event(move |_, event| {
        let is_from_user = !matches!(
            event.event_type(),
            gdk::EventType::FocusChange | gdk::EventType::LeaveNotify
        );
        // The timer stands still while the computer sleeps.
        if is_from_user && is_due() {
            lock();
            return glib::Propagation::Stop;
        }
        if is_from_user {
            note_presence();
        }
        glib::Propagation::Proceed
    });
    window.add_controller(events);
    let window = window.downgrade();
    ON_AWAY.replace(Some(Rc::new(move || {
        if window.upgrade().is_some() {
            on_away();
        }
    })));
    schedule();
}

fn note_presence() {
    LAST_SEEN.set(SystemTime::now());
}

fn time_away() -> Duration {
    // A clock that was set back starts the wait again.
    LAST_SEEN.get().elapsed().unwrap_or_default()
}

fn is_due() -> bool {
    LIMIT.get() > 0 && !is_locked() && time_away().as_secs() >= LIMIT.get()
}

/// Waits for the rest of the time; every use of the window in between makes it longer.
fn schedule() {
    if let Some(timer) = TIMER.take() {
        timer.remove();
    }
    let is_wanted = passcode::is_set() && !is_locked();
    LIMIT.set(if is_wanted {
        passcode::auto_lock().unsigned_abs().into()
    } else {
        0
    });
    if LIMIT.get() == 0 {
        return;
    }
    let left = Duration::from_secs(LIMIT.get()).saturating_sub(time_away());
    let timer = glib::timeout_add_local_once(left + Duration::from_secs(1), || {
        TIMER.take();
        if is_due() {
            if let Some(on_away) = ON_AWAY.with_borrow(Clone::clone) {
                on_away();
            }
        } else {
            schedule();
        }
    });
    TIMER.replace(Some(timer));
}
