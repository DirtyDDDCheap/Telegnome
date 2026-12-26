//! The preview of the link in the text that is being written.

use std::time::Duration;

use tdlib_rs::enums::{LinkPreview, TextEntityType};
use tdlib_rs::functions;
use tdlib_rs::types::{FormattedText, LinkPreviewOptions};

use crate::components::link_card::LinkCard;
use crate::libs::tdlib::{self, call};

/// Typing on within this time asks Telegram only once.
pub const DELAY: Duration = Duration::from_millis(600);

/// Links that the menu offers besides the shown one.
pub const MAX_OTHERS: usize = 5;
const MAX_LABEL_CHARS: usize = 32;

#[derive(Default)]
pub struct Draft {
    /// The addresses in the text. The preview stays until they change.
    addresses: Vec<String>,
    pub card: Option<LinkCard>,
    /// How the user wants the preview.
    options: LinkPreviewOptions,
    /// Bumped by every change, so a late answer is ignored.
    pub generation: u64,
}

impl Draft {
    /// Returns whether the text has other addresses now, which need a preview.
    pub fn update(&mut self, text: &FormattedText) -> bool {
        let addresses = addresses_in(text);
        if addresses == self.addresses {
            return false;
        }
        // The place holds for any link, the other choices were about the old one.
        let show_above_text = self.options.show_above_text && !addresses.is_empty();
        *self = Self {
            addresses,
            card: None,
            options: LinkPreviewOptions {
                show_above_text,
                ..Default::default()
            },
            generation: self.generation + 1,
        };
        !self.addresses.is_empty()
    }

    pub fn drop_card(&mut self) {
        self.card = None;
        self.options.is_disabled = true;
        self.generation += 1;
    }

    pub fn is_above_text(&self) -> bool {
        self.options.show_above_text
    }

    pub fn toggle_place(&mut self) {
        self.options.show_above_text = !self.options.show_above_text;
    }

    /// `None` for a preview that comes in one size.
    pub fn is_large(&self) -> Option<bool> {
        let card = self.card.as_ref().filter(|card| card.can_resize)?;
        Some(self.options.force_large_media || (card.is_large && !self.options.force_small_media))
    }

    pub fn toggle_size(&mut self) {
        if let Some(is_large) = self.is_large() {
            self.options.force_large_media = !is_large;
            self.options.force_small_media = is_large;
        }
    }

    /// The links that the message could show a preview of instead.
    pub fn others(&self) -> impl Iterator<Item = &str> {
        let shown = match self.options.url.as_str() {
            "" => self.addresses.first().map_or("", String::as_str),
            url => url,
        };
        self.addresses
            .iter()
            .map(String::as_str)
            .filter(move |address| *address != shown)
    }

    /// Takes another link of the text. Its preview has to be asked for.
    pub fn choose(&mut self, address: String) {
        self.options = LinkPreviewOptions {
            url: address,
            show_above_text: self.options.show_above_text,
            ..Default::default()
        };
        self.generation += 1;
    }

    pub fn options(&self) -> Option<LinkPreviewOptions> {
        (self.options != LinkPreviewOptions::default()).then(|| self.options.clone())
    }
}

pub async fn fetch(text: FormattedText, options: Option<LinkPreviewOptions>) -> Option<LinkCard> {
    let request = functions::get_link_preview(text, options, tdlib::client_id());
    let LinkPreview::LinkPreview(preview) = call(request).await.ok()?;
    Some(LinkCard::new(&preview))
}

pub fn shortened(address: &str) -> String {
    let mut label: String = address.chars().take(MAX_LABEL_CHARS).collect();
    if label.len() < address.len() {
        label.push('…');
    }
    label
}

fn addresses_in(text: &FormattedText) -> Vec<String> {
    let hidden = text
        .entities
        .iter()
        .filter_map(|entity| match &entity.r#type {
            TextEntityType::TextUrl(link) => Some(link.url.clone()),
            _ => None,
        });
    let mut addresses = Vec::new();
    let shown = text
        .text
        .split_whitespace()
        .map(|word| word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']))
        .filter(|word| is_address(word))
        .map(str::to_owned);
    for address in shown.chain(hidden) {
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    addresses
}

/// Rough: Telegram decides, this only saves it from being asked about every text.
fn is_address(word: &str) -> bool {
    if word.contains("://") {
        return true;
    }
    let host = word.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('.').is_some_and(|(name, zone)| {
        !name.is_empty()
            && !host.contains('@')
            && zone.chars().count() >= 2
            && zone.chars().all(char::is_alphabetic)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> FormattedText {
        FormattedText {
            text: text.into(),
            entities: Vec::new(),
        }
    }

    #[test]
    fn finds_addresses() {
        for word in ["https://a", "gnome.org", "t.me/durov", "дім.укр/a?b#c"] {
            assert!(is_address(word), "{word}");
        }
        for word in ["hi", "end.", "...", "3.14", "a@b.org", "e.g."] {
            assert!(!is_address(word), "{word}");
        }
    }

    #[test]
    fn a_dropped_preview_comes_back_with_another_address() {
        let mut draft = Draft::default();
        assert!(!draft.update(&text("hello")));
        assert!(draft.update(&text("see gnome.org")));
        assert!(!draft.update(&text("see gnome.org now")));
        draft.drop_card();
        assert!(!draft.update(&text("look, gnome.org")));
        assert!(draft.options().is_some());
        assert!(draft.update(&text("see gtk.org")));
        assert!(draft.options().is_none());
        assert!(!draft.update(&text("")));
    }

    #[test]
    fn choices_hold_for_their_link_and_the_place_for_all() {
        let mut draft = Draft::default();
        draft.update(&text("gnome.org, then gtk.org."));
        assert_eq!(draft.others().collect::<Vec<_>>(), ["gtk.org"]);
        draft.toggle_place();
        draft.choose("gtk.org".into());
        assert_eq!(draft.others().collect::<Vec<_>>(), ["gnome.org"]);
        let options = draft.options().unwrap_or_default();
        assert!(options.show_above_text && options.url == "gtk.org");

        draft.update(&text("gnome.org"));
        let options = draft.options().unwrap_or_default();
        assert!(options.show_above_text && options.url.is_empty());
        draft.update(&text(""));
        assert!(draft.options().is_none());
    }
}
