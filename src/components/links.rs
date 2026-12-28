use gettextrs::gettext;
use relm4::gtk::{self, gio, glib, prelude::*};

use crate::components::widgets::confirm;

const ALLOWED_SCHEMES: [&str; 5] = ["http", "https", "tg", "mailto", "tel"];

/// The scheme of a link that copies its text, for monospace parts of a message.
const COPY_SCHEME: &str = "ggram-copy:";

/// The scheme of a time in a text, in seconds.
const TIME_SCHEME: &str = "ggram-time:";

/// The scheme of a #hashtag or $CASHTAG in a text.
const TAG_SCHEME: &str = "ggram-tag:";

/// The scheme of a bot's /command in a text.
const COMMAND_SCHEME: &str = "ggram-command:";

/// The scheme of a message of the shown chat.
const MESSAGE_SCHEME: &str = "ggram-message:";

/// Someone a link leads to inside Telegram.
#[derive(Debug, PartialEq)]
pub enum Person {
    Username(String),
    User(i64),
}

pub fn copy_link(text: &str) -> String {
    format!(
        "{COPY_SCHEME}{}",
        glib::Uri::escape_string(text, None, true)
    )
}

/// The text that a [`copy_link`] copies.
pub fn text_to_copy(uri: &str) -> Option<String> {
    let text = uri.strip_prefix(COPY_SCHEME)?;
    glib::Uri::unescape_string(text, None).map(Into::into)
}

pub fn tag_link(tag: &str) -> String {
    format!("{TAG_SCHEME}{}", glib::Uri::escape_string(tag, None, true))
}

/// The tag of a [`tag_link`].
pub fn tag(uri: &str) -> Option<String> {
    let tag = uri.strip_prefix(TAG_SCHEME)?;
    glib::Uri::unescape_string(tag, None).map(Into::into)
}

pub fn command_link(command: &str) -> String {
    format!(
        "{COMMAND_SCHEME}{}",
        glib::Uri::escape_string(command, None, true)
    )
}

/// The command of a [`command_link`], with its slash.
pub fn command(uri: &str) -> Option<String> {
    let command = uri.strip_prefix(COMMAND_SCHEME)?;
    glib::Uri::unescape_string(command, None).map(Into::into)
}

pub fn message_link(message_id: i64) -> String {
    format!("{MESSAGE_SCHEME}{message_id}")
}

/// The id of a [`message_link`].
pub fn message(uri: &str) -> Option<i64> {
    uri.strip_prefix(MESSAGE_SCHEME)?.parse().ok()
}

/// The window searches a tag; the chat is where it was clicked, 0 without one.
pub const TAG_ACTION: &str = "win.search-tag";

pub fn search_tag(parent: &impl IsA<gtk::Widget>, tag: &str, chat_id: Option<i64>) {
    let target = (tag, chat_id.unwrap_or_default()).to_variant();
    let _ = parent.activate_action(TAG_ACTION, Some(&target));
}

pub fn tag_action(on_tag: impl Fn(String, i64) + 'static) -> gio::SimpleAction {
    let name = TAG_ACTION.trim_start_matches("win.");
    let action = gio::SimpleAction::new(name, Some(&<(String, i64)>::static_variant_type()));
    action.connect_activate(move |_, target| {
        if let Some((tag, chat_id)) = target.and_then(|it| it.get::<(String, i64)>()) {
            on_tag(tag, chat_id);
        }
    });
    action
}

pub fn time_link(seconds: i32) -> String {
    format!("{TIME_SCHEME}{seconds}")
}

/// The seconds of a [`time_link`].
pub fn time(uri: &str) -> Option<i32> {
    uri.strip_prefix(TIME_SCHEME)?.parse().ok()
}

/// The page of a video, for the sites that can start it later than at its beginning.
pub fn at_time(url: &str, seconds: i32) -> String {
    let is_youtube = ["youtube.com/", "youtu.be/"]
        .iter()
        .any(|site| url.contains(site));
    if !is_youtube || url.contains('#') {
        return url.to_owned();
    }
    let mark = if url.contains('?') { '&' } else { '?' };
    format!("{url}{mark}t={seconds}s")
}

pub fn user_link(user_id: i64) -> String {
    format!("tg://user?id={user_id}")
}

/// `t.me/name` and `tg://user?id=`; not links with more in them, such as `t.me/name/12`.
pub fn person(uri: &str) -> Option<Person> {
    if let Some(id) = uri.strip_prefix("tg://user?id=") {
        return id.parse().ok().map(Person::User);
    }
    let address = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))?;
    let name = address
        .strip_prefix("t.me/")
        .or_else(|| address.strip_prefix("telegram.me/"))?
        .trim_end_matches('/');
    let is_username = (4..=32).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    is_username.then(|| Person::Username(name.to_owned()))
}

/// The window opens links to Telegram itself.
pub const TELEGRAM_ACTION: &str = "win.telegram-link";

pub fn telegram_action(on_link: impl Fn(String) + 'static) -> gio::SimpleAction {
    let name = TELEGRAM_ACTION.trim_start_matches("win.");
    let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
    action.connect_activate(move |_, uri| {
        if let Some(uri) = uri.and_then(|uri| uri.get::<String>()) {
            on_link(uri);
        }
    });
    action
}

/// Whether Telegram may have a place for the link.
pub fn is_telegram(uri: &str) -> bool {
    const HOSTS: [&str; 3] = ["t.me", "telegram.me", "telegram.dog"];
    let Ok(uri) = glib::Uri::parse(uri, glib::UriFlags::NONE) else {
        return false;
    };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    let is_known = |known: &str| {
        // Such as name.t.me.
        host == known
            || host
                .strip_suffix(known)
                .is_some_and(|name| name.ends_with('.'))
    };
    match uri.scheme().to_ascii_lowercase().as_str() {
        "tg" => true,
        "http" | "https" => HOSTS.into_iter().any(is_known),
        _ => false,
    }
}

pub fn open(parent: &impl IsA<gtk::Widget>, uri: &str) {
    if let Some(tag) = tag(uri) {
        search_tag(parent, &tag, None);
    } else if is_telegram(uri) {
        let _ = parent.activate_action(TELEGRAM_ACTION, Some(&uri.to_variant()));
    } else {
        ask_to_open(parent, uri);
    }
}

/// Whether the system would hand the link to this very app.
pub fn comes_back(uri: &str) -> bool {
    let scheme = glib::Uri::peek_scheme(uri);
    let app = scheme.and_then(|scheme| gio::AppInfo::default_for_uri_scheme(&scheme));
    let id = app.and_then(|app| app.id());
    id.is_some_and(|id| id.trim_end_matches(".desktop") == crate::APP_ID)
}

/// Leaves this app for the link, after a question.
pub fn ask_to_open(parent: &impl IsA<gtk::Widget>, uri: &str) {
    if !is_allowed(uri) {
        return;
    }
    let (launcher, uri_owned) = (parent.clone(), uri.to_owned());
    confirm(
        parent,
        &gettext("Open This Link?"),
        uri,
        &gettext("_Open"),
        move || launch(&launcher, &uri_owned),
    );
}

/// Opens a link in its app without a question.
pub fn launch(parent: &impl IsA<gtk::Widget>, uri: &str) {
    if !is_allowed(uri) {
        return;
    }
    let window = parent.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(uri).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
}

fn is_allowed(uri: &str) -> bool {
    glib::Uri::peek_scheme(uri)
        .is_some_and(|scheme| ALLOWED_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names_are_people() {
        let name = |name: &str| Some(Person::Username(name.to_owned()));
        assert_eq!(person("https://t.me/durov"), name("durov"));
        assert_eq!(person("http://t.me/some_bot/"), name("some_bot"));
        assert_eq!(person(&user_link(42)), Some(Person::User(42)));
        for other in [
            "https://t.me/durov/12",
            "https://t.me/+abcdef",
            "https://t.me/share?url=x",
            "https://example.com/durov",
            "tg://resolve?domain=durov",
        ] {
            assert_eq!(person(other), None, "{other}");
        }
    }

    #[test]
    fn telegram_has_its_own_links() {
        for uri in [
            "https://t.me/durov/12",
            "http://name.t.me",
            "tg://settings",
            "https://T.me/+a",
        ] {
            assert!(is_telegram(uri), "{uri}");
        }
        for uri in [
            "https://not-t.me/a",
            "https://example.com/t.me",
            "mailto:a@t.me",
            "t.me/a",
        ] {
            assert!(!is_telegram(uri), "{uri}");
        }
    }

    #[test]
    fn copied_text_survives_the_link() {
        let text = "a <b> & \"c\"\n\t100% привіт 🚉";
        assert_eq!(text_to_copy(&copy_link(text)).as_deref(), Some(text));
        assert_eq!(text_to_copy("https://t.me/durov"), None);
    }
}
