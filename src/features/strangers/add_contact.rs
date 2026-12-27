//! Adds the other person of a chat to the contacts, under a name of the user's choice.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::UserFullInfo;
use tdlib_rs::functions;
use tdlib_rs::types::{ImportedContact, User};

use crate::components::widgets::{ask_before_discarding, refit};
use crate::libs::tdlib::{call, client_id};

const WIDTH: i32 = 400;

pub fn present(parent: &impl IsA<gtk::Widget>, user: &User, on_notice: impl Fn(String) + 'static) {
    let entry = |title: String, text: &str| {
        adw::EntryRow::builder()
            .title(title)
            .text(text)
            .activates_default(true)
            .build()
    };
    let first = entry(gettext("First Name"), &user.first_name);
    let last = entry(gettext("Last Name"), &user.last_name);
    let names = adw::PreferencesGroup::new();
    names.add(&first);
    names.add(&last);
    let share = adw::SwitchRow::builder()
        .title(gettext("Share My Phone Number"))
        .subtitle(
            gettext("You can make your phone visible to {name}.")
                .replace("{name}", &user.first_name),
        )
        .build();
    let sharing = adw::PreferencesGroup::builder().visible(false).build();
    sharing.add(&share);

    let page = adw::PreferencesPage::new();
    page.add(&names);
    page.add(&sharing);
    let add = gtk::Button::builder()
        .label(gettext("Add"))
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&add);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(gettext("Add Contact"))
        .content_width(WIDTH)
        .child(&view)
        .default_widget(&add)
        .build();

    let (typed_first, typed_last) = (first.clone(), last.clone());
    let known = (user.first_name.clone(), user.last_name.clone());
    ask_before_discarding(&dialog, move || {
        (typed_first.text().as_str(), typed_last.text().as_str()) != (&known.0, &known.1)
    });
    let button = add.downgrade();
    first.connect_changed(move |first| {
        if let Some(button) = button.upgrade() {
            button.set_sensitive(!first.text().trim().is_empty());
        }
    });

    let user_id = user.id;
    let (asks, sheet) = (sharing.downgrade(), dialog.downgrade());
    glib::spawn_future_local(async move {
        let info = call(functions::get_user_full_info(user_id, client_id())).await;
        if let (Some(sharing), Ok(UserFullInfo::UserFullInfo(info))) = (asks.upgrade(), info) {
            sharing.set_visible(info.need_phone_number_privacy_exception);
            if let Some(sheet) = sheet.upgrade() {
                refit(&sheet);
            }
        }
    });

    let window = dialog.downgrade();
    let name = user.first_name.clone();
    let on_notice = std::rc::Rc::new(on_notice);
    add.connect_clicked(move |_| {
        let contact = ImportedContact {
            first_name: first.text().trim().to_owned(),
            last_name: last.text().trim().to_owned(),
            ..Default::default()
        };
        let shares = sharing.is_visible() && share.is_active();
        let request = functions::add_contact(user_id, contact, shares, client_id());
        let (window, on_notice, name) = (window.clone(), on_notice.clone(), name.clone());
        glib::spawn_future_local(async move {
            let result = call(request).await;
            if let Some(window) = window.upgrade().filter(|_| result.is_ok()) {
                window.force_close();
            }
            on_notice(match result {
                Ok(()) => gettext("{name} is now in your contacts").replace("{name}", &name),
                Err(error) => error.to_string(),
            });
        });
    });
    dialog.present(Some(parent));
}
