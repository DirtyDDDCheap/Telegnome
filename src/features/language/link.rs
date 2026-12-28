//! `t.me/setlanguage/…`: asks before a language pack is used.

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk::{self, glib};
use tdlib_rs::types::LanguagePackInfo;

use super::{Choice, choose, download, restart_text};
use crate::components::links;
use crate::libs::tdlib::TdError;

pub async fn info(id: String) -> Result<LanguagePackInfo, TdError> {
    download::info(id).await
}

/// `on_done` gets what to tell the user.
pub fn ask_to_change(
    parent: &impl IsA<gtk::Widget>,
    info: LanguagePackInfo,
    on_done: impl Fn(String) + 'static,
) {
    let choice = Choice::Pack(info.id.clone());
    if Choice::current() == choice {
        let text = gettext("The language {name} is already active.");
        on_done(text.replace("{name}", &info.native_name));
        return;
    }
    if info.translated_string_count == 0 {
        say_it_is_empty(parent, &info);
        return;
    }

    let dialog = adw::AlertDialog::new(Some(&gettext("Change Language?")), None);
    dialog.set_body_use_markup(true);
    dialog.set_body(&question(&info));
    dialog.add_responses(&[
        ("cancel", &gettext("_Cancel")),
        ("change", &gettext("Change")),
    ]);
    dialog.set_response_appearance("change", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("change"));
    dialog.set_close_response("cancel");
    let on_done = std::rc::Rc::new(on_done);
    dialog.connect_response(Some("change"), move |_, _| {
        let (choice, on_done) = (choice.clone(), on_done.clone());
        relm4::spawn_local(async move {
            on_done(match choose(&choice, info.is_official).await {
                Ok(()) => restart_text(),
                Err(error) => error.to_string(),
            });
        });
    });
    dialog.present(Some(parent));
}

/// Pango markup.
fn question(info: &LanguagePackInfo) -> String {
    let template = if info.is_official {
        gettext(
            "You are about to apply the language pack <b>{name}</b>.\n\nThis will translate the entire interface. You can suggest corrections in the <a href=\"{url}\">translation panel</a>.\n\nYou can change your language back at any time in Settings.",
        )
    } else {
        gettext(
            "You are about to apply the custom language pack <b>{name}</b> that is {percent}% complete.\n\nThis will translate the entire interface. You can suggest corrections on the <a href=\"{url}\">translation platform</a>.\n\nYou can change your language back at any time in Settings.",
        )
    };
    template
        .replace("{percent}", &percent(info).to_string())
        .replace("{url}", &glib::markup_escape_text(&info.translation_url))
        .replace("{name}", &glib::markup_escape_text(&info.native_name))
}

/// Not 100 while something is missing.
fn percent(info: &LanguagePackInfo) -> i64 {
    let (done, all) = (info.translated_string_count, info.total_string_count.max(1));
    (i64::from(done) * 100 / i64::from(all)).min(100)
}

fn say_it_is_empty(parent: &impl IsA<gtk::Widget>, info: &LanguagePackInfo) {
    let text = gettext(
        "Unfortunately, this custom language pack ({name}) doesn't contain data for Telegram macOS. You can contribute to this language pack using the translations platform.",
    );
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Insufficient Data")),
        Some(&text.replace("{name}", &info.native_name)),
    );
    dialog.add_responses(&[
        ("cancel", &gettext("_Cancel")),
        ("platform", &gettext("Translation Platform")),
    ]);
    dialog.set_close_response("cancel");
    let (parent_shown, url) = (parent.clone(), info.translation_url.clone());
    dialog.connect_response(Some("platform"), move |_, _| {
        links::ask_to_open(&parent_shown, &url);
    });
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_the_pack_and_how_complete_it_is() {
        let info = LanguagePackInfo {
            native_name: "R&D".to_owned(),
            translation_url: "https://translations.telegram.org/rd/".to_owned(),
            total_string_count: 1000,
            translated_string_count: 999,
            ..Default::default()
        };
        let text = question(&info);
        assert!(text.contains("<b>R&amp;D</b>"), "{text}");
        assert!(text.contains("99%"), "{text}");
        assert!(text.contains("href=\"https://translations.telegram.org/rd/\""));
    }
}
