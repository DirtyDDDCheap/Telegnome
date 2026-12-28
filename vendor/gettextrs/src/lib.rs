//! `gettextrs` with a language pack in front: every text is looked up there first, and in the
//! catalogs when the pack doesn't have it. The app uses it under the name `gettextrs`.

use std::sync::OnceLock;

pub use gettextrs::*;

/// Gets the context, the English text and, for plurals, the count.
type Lookup = Box<dyn Fn(Option<&str>, &str, Option<u32>) -> Option<String> + Send + Sync>;

static PACK: OnceLock<Lookup> = OnceLock::new();

/// Only the first call counts: texts on the screen don't change their language.
pub fn use_pack(
    lookup: impl Fn(Option<&str>, &str, Option<u32>) -> Option<String> + Send + Sync + 'static,
) {
    let _ = PACK.set(Box::new(lookup));
}

fn in_pack(context: Option<&str>, text: &str, count: Option<u32>) -> Option<String> {
    PACK.get().and_then(|lookup| lookup(context, text, count))
}

pub fn gettext<T: Into<String>>(text: T) -> String {
    let text = text.into();
    in_pack(None, &text, None).unwrap_or_else(|| gettextrs::gettext(text))
}

pub fn ngettext<T: Into<String>, S: Into<String>>(one: T, many: S, count: u32) -> String {
    let one = one.into();
    in_pack(None, &one, Some(count)).unwrap_or_else(|| gettextrs::ngettext(one, many, count))
}

pub fn pgettext<T: Into<String>, U: Into<String>>(context: T, text: U) -> String {
    let (context, text) = (context.into(), text.into());
    in_pack(Some(&context), &text, None).unwrap_or_else(|| gettextrs::pgettext(context, text))
}
