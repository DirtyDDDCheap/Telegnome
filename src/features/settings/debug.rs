//! A hidden page: ten quick clicks on the version at the end of the settings open it.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::section_page;
use crate::libs::paths;
use crate::modules::demo::{self, Account};

const CLICKS: i32 = 10;

/// The version of the app, which leads to the page.
pub fn version(
    navigation: &adw::NavigationView,
    quit: impl Fn() + Clone + 'static,
) -> adw::PreferencesGroup {
    let label = gtk::Label::builder()
        .label(format!("Telegnome {}", env!("CARGO_PKG_VERSION")))
        .halign(gtk::Align::Center)
        .css_classes(["settings-version", "dim-label"])
        .build();
    let click = gtk::GestureClick::new();
    let navigation = navigation.clone();
    click.connect_pressed(move |_, count, _, _| {
        if count == CLICKS {
            navigation.push(&page(quit.clone()));
        }
    });
    label.add_controller(click);
    let group = adw::PreferencesGroup::new();
    group.add(&label);
    group
}

fn page(quit: impl Fn() + Clone + 'static) -> adw::NavigationPage {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Demo Account"))
        .description(gettext(
            "Telegnome closes and opens again with made-up chats. Nothing you do there reaches Telegram, and your own account stays as it is.",
        ))
        .build();
    let choices = if paths::is_demo() {
        vec![(
            Account::Real,
            gettext("Back to Your Account"),
            String::new(),
        )]
    } else {
        vec![
            (
                Account::Demo,
                gettext("Open the Demo Account"),
                String::new(),
            ),
            (
                Account::BigDemo,
                gettext("Open the Big Demo Account"),
                gettext("With 400 more chats and 8 folders"),
            ),
        ]
    };
    for (account, title, subtitle) in choices {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle)
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let quit = quit.clone();
        row.connect_activated(move |_| {
            demo::open_next(account);
            quit();
        });
        group.add(&row);
    }
    let content = adw::PreferencesPage::new();
    content.add(&group);
    section_page(&gettext("Debug"), &content)
}
