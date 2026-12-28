//! The other ways to send, behind a right click or a long press on a send button.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk::prelude::*;
use relm4::gtk::{self, gdk, gio, glib, graphene};
use tdlib_rs::enums::MessageSchedulingState;

use crate::components::widgets::popup_menu;
use crate::features::message_effect::chooser::{self, Offer};
use crate::features::schedule::{self, Purpose, Question};
use crate::modules::delivery::Delivery;

const GAP: f64 = 6.0;

/// What the open chat allows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ways {
    pub is_silent: bool,
    pub is_later: bool,
    pub is_when_online: bool,
    /// In Saved Messages.
    pub is_reminder: bool,
}

/// `ways` answers `None` while there is nothing to send that way.
pub fn install(
    button: &gtk::Button,
    effects: Offer,
    ways: impl Fn() -> Option<Ways> + 'static,
    on_pick: impl Fn(Delivery) + 'static,
) {
    let on_pick: Rc<dyn Fn(Delivery)> = Rc::new(on_pick);
    let target = button.downgrade();
    let open = Rc::new(move || {
        let (Some(button), Some(ways)) = (target.upgrade(), ways()) else {
            return false;
        };
        show(&button, ways, &effects, &on_pick);
        true
    });

    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let press = open.clone();
    click.connect_pressed(move |_, _, _, _| {
        press();
    });
    button.add_controller(click);

    let hold = gtk::GestureLongPress::new();
    // Before the button's own click, which would send.
    hold.set_propagation_phase(gtk::PropagationPhase::Capture);
    let press = open.clone();
    hold.connect_pressed(move |hold, _, _| {
        if press() {
            hold.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    button.add_controller(hold);

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"),
        Some(gtk::CallbackAction::new(move |_, _| {
            open();
            glib::Propagation::Stop
        })),
    ));
    button.add_controller(keys);
}

/// The menu of the mark that shows the picked effect.
pub fn show_effects(button: &gtk::Widget, effects: &Offer) {
    let menu = gio::Menu::new();
    menu.append(Some(&gettext("Remove")), Some("effect.delete"));
    let action = gio::SimpleAction::new("delete", None);
    let chosen = effects.clone();
    action.connect_activate(move |_, _| chosen.pick(None));
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);
    popup_menu(Some(button), &menu, 0.0, 0.0, &|menu| {
        menu.popover.insert_action_group("effect", Some(&actions));
        chooser::fill(menu, effects);
    });
}

fn show(button: &gtk::Button, ways: Ways, effects: &Offer, on_pick: &Rc<dyn Fn(Delivery)>) {
    let menu = gio::Menu::new();
    let actions = gio::SimpleActionGroup::new();
    let add = |name: &str, label: String, run: Box<dyn Fn()>| {
        menu.append(Some(&label), Some(&format!("send.{name}")));
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| run());
        actions.add_action(&action);
    };

    if ways.is_silent {
        let pick = on_pick.clone();
        let run = move || pick(Delivery::Silent);
        add("silent", gettext("Send Without Sound"), Box::new(run));
    }
    if ways.is_later {
        let label = if ways.is_reminder {
            gettext("Set a Reminder")
        } else {
            gettext("Schedule Message")
        };
        let (pick, button) = (on_pick.clone(), button.downgrade());
        let run = move || {
            let Some(button) = button.upgrade() else {
                return;
            };
            let pick = pick.clone();
            let question = Question {
                purpose: Purpose::of_message(ways.is_reminder),
                can_wait_online: ways.is_when_online,
                current: None,
            };
            schedule::present(&button, question, move |state| pick(Delivery::Later(state)));
        };
        add("later", label, Box::new(run));
    }
    if ways.is_when_online {
        let pick = on_pick.clone();
        let run = move || pick(Delivery::Later(MessageSchedulingState::SendWhenOnline));
        add("online", gettext("Send When Online"), Box::new(run));
    }

    if menu.n_items() > 0 {
        let below = place_below(button);
        popup_menu(Some(button.upcast_ref()), &menu, 0.0, below, &|menu| {
            menu.popover.insert_action_group("send", Some(&actions));
            chooser::fill(menu, effects);
        });
    }
}

/// Where the menu starts. At the bottom of a window GTK puts it above that place, so there it
/// is the top of the button.
fn place_below(button: &gtk::Button) -> f64 {
    let root = button.root().and_upcast::<gtk::Widget>();
    let is_high = root.is_some_and(|root| {
        let top = button.compute_point(&root, &graphene::Point::zero());
        top.is_some_and(|top| top.y() < root.height() as f32 / 2.0)
    });
    if is_high {
        f64::from(button.height()) + GAP
    } else {
        0.0
    }
}
