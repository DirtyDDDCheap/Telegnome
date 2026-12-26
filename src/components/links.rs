use gettextrs::gettext;
use relm4::gtk::{self, gio, glib, prelude::*};

use crate::components::widgets::confirm;

const ALLOWED_SCHEMES: [&str; 5] = ["http", "https", "tg", "mailto", "tel"];

/// The scheme of a link that copies its text, for monospace parts of a message.
const COPY_SCHEME: &str = "ggram-copy:";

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

pub fn open(parent: &impl IsA<gtk::Widget>, uri: &str) {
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
    fn copied_text_survives_the_link() {
        let text = "a <b> & \"c\"\n\t100% привіт 🚉";
        assert_eq!(text_to_copy(&copy_link(text)).as_deref(), Some(text));
        assert_eq!(text_to_copy("https://t.me/durov"), None);
    }
}
