//! "Mute" in a menu opens the times beside it; a click on the line itself mutes for good.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{gio, glib};
use tdlib_rs::enums::MessageSchedulingState;

use crate::components::submenu::{self, Level};
use crate::components::widgets::MenuParts;
use crate::features::schedule::{self, Purpose, Question};
use crate::features::settings::present_for_chat;
use crate::libs::tdlib::MUTE_FOREVER_S;
use crate::modules::store;

const HOUR: i32 = 60 * 60;
const DAY: i32 = 24 * HOUR;

/// The id in the line's target, 0 without one, and the seconds.
type Target = (i64, i32);

/// The action that the times do: in the group of `line_action`, beside it.
pub fn action(on_pick: impl Fn(i64, i32) + 'static) -> gio::SimpleAction {
    let action = gio::SimpleAction::new("mute-for", Some(&Target::static_variant_type()));
    action.connect_activate(move |_, target| {
        if let Some((id, seconds)) = target.and_then(glib::Variant::get::<Target>) {
            on_pick(id, seconds);
        }
    });
    action
}

/// The widget that the menu hangs on has the actions. "Unmute" is another action, so it has no
/// times. `chat_id` gives the menu a line for all other settings of the chat.
pub fn attach_to(menu: &MenuParts, line_action: &str, chat_id: Option<i64>) {
    let (Some(line), Some((group, _)), Some(parent)) = (
        submenu::line_of(&menu.items, line_action),
        line_action.split_once('.'),
        menu.popover.parent(),
    ) else {
        return;
    };
    let id: i64 = line
        .action_target_value()
        .and_then(|id| id.get())
        .unwrap_or_default();
    let pick = format!("{group}.mute-for");
    let parent = parent.downgrade();
    submenu::attach(&line, Level::First, move |lines| {
        let times = [
            (gettext("For 1 Hour"), HOUR),
            (gettext("For 8 Hours"), 8 * HOUR),
            (gettext("For 3 Days"), 3 * DAY),
        ];
        for (label, seconds) in times {
            let line = lines.add(&label, &pick, Some(&(id, seconds).to_variant()));
            submenu::set_icon(&line, "ggram-clock-symbolic");
        }
        lines.separate();
        let until = lines.add_plain(&gettext("Mute Until…"), "ggram-calendar-symbolic");
        let forever = (id, MUTE_FOREVER_S).to_variant();
        let forever = lines.add(&gettext("Forever"), &pick, Some(&forever));
        submenu::set_icon(&forever, "ggram-muted-symbolic");

        if let Some(chat_id) = chat_id {
            lines.separate();
            let own = lines.add_plain(&gettext("Customize…"), "ggram-settings-symbolic");
            let (menu, parent) = (lines.menu.downgrade(), parent.clone());
            own.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                if let (Some(parent), Some(store)) = (parent.upgrade(), store::shared()) {
                    present_for_chat(&parent, &store, chat_id, || {});
                }
            });
        }

        let menu = lines.menu.downgrade();
        until.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            if let Some(parent) = parent.upgrade() {
                ask_until(&parent, pick.clone(), id);
            }
        });
    });
}

fn ask_until(parent: &gtk::Widget, action: String, id: i64) {
    let question = Question {
        purpose: Purpose::Mute,
        ..Default::default()
    };
    let weak = parent.downgrade();
    schedule::present(parent, question, move |state| {
        let MessageSchedulingState::SendAtDate(at) = state else {
            return;
        };
        let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
        let seconds = i32::try_from(i64::from(at.send_date) - now).unwrap_or(MUTE_FOREVER_S);
        if let Some(parent) = weak.upgrade() {
            let _ = parent.activate_action(&action, Some(&(id, seconds.max(1)).to_variant()));
        }
    });
}
