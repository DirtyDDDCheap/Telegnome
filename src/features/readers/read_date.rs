//! When the other person of a private chat read a message.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::glib;
use tdlib_rs::enums::MessageReadDate;
use tdlib_rs::functions;
use tdlib_rs::types::ReadDatePrivacySettings;

use crate::components::widgets::{confirm, menu_item};
use crate::libs::format;
use crate::libs::tdlib::{call, client_id, fire};

/// The line is there at once, so the menu doesn't grow under the pointer later.
pub async fn add_menu_line(items: &glib::WeakRef<gtk::Box>, (chat_id, message_id): (i64, i64)) {
    let (button, label) = menu_item("…", Some("ggram-double-check-symbolic"));
    button.set_sensitive(false);
    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    {
        let Some(items) = items.upgrade() else {
            return;
        };
        items.append(&separator);
        items.append(&button);
    }

    let request = functions::get_message_read_date(chat_id, message_id, client_id());
    match call(request).await {
        Ok(MessageReadDate::Read(read)) => label.set_label(
            &read_at(&format::format_day(read.read_date))
                .replace("{time}", &format::format_time(read.read_date)),
        ),
        Ok(MessageReadDate::MyPrivacyRestricted) => {
            label.set_label(&gettext("Show Read Date"));
            button.set_sensitive(true);
            button.connect_clicked(ask_to_show);
        }
        // Not read yet, too long ago, or the other person hides it.
        Ok(_) | Err(_) => {
            if let Some(items) = items.upgrade() {
                items.remove(&separator);
                items.remove(&button);
            }
        }
    }
}

/// "Today" is written small inside of a sentence, but "26 Dec" isn't.
fn read_at(day: &str) -> String {
    if day == gettext("Today") {
        gettext("Read today at {time}")
    } else if day == gettext("Yesterday") {
        gettext("Read yesterday at {time}")
    } else {
        gettext("Read {day} at {time}").replace("{day}", day)
    }
}

/// Telegram tells it only to people who don't hide their own.
fn ask_to_show(button: &gtk::Button) {
    let window = button.root();
    if let Some(menu) = button.ancestor(gtk::Popover::static_type())
        && let Ok(menu) = menu.downcast::<gtk::Popover>()
    {
        menu.popdown();
    }
    let Some(window) = window else {
        return;
    };
    confirm(
        &window,
        &gettext("Show Your Read Time?"),
        &gettext(
            "To see when others read your messages, let them see when you read theirs. You can change it in Settings → Privacy → Last Seen.",
        ),
        &gettext("Show"),
        || {
            let settings = ReadDatePrivacySettings {
                show_read_date: true,
            };
            fire(functions::set_read_date_privacy_settings(
                settings,
                client_id(),
            ));
        },
    );
}
