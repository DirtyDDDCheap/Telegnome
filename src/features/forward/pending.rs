use gettextrs::{gettext, ngettext};

use crate::components::custom_emoji::Places;
use crate::features::media::Preview;

/// Messages on their way to another chat, shown over its composer until they are sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forward {
    pub from_chat_id: i64,
    pub message_ids: Vec<i64>,
    /// One line about the messages.
    pub markup: String,
    /// The custom emoji in it.
    pub places: Places,
    pub image: Option<Preview>,
    pub has_caption: bool,
    pub hides_sender: bool,
    pub hides_caption: bool,
}

impl Forward {
    pub fn title(&self) -> String {
        let count = self.message_ids.len();
        let title = ngettext(
            "Forward Message",
            "Forward {count} Messages",
            u32::try_from(count).unwrap_or(u32::MAX),
        )
        .replace("{count}", &count.to_string());
        let hidden = match (self.hides_sender, self.hides_caption) {
            (_, true) => gettext("sender and caption hidden"),
            (true, false) => gettext("sender hidden"),
            (false, false) => return title,
        };
        format!("{title} · {hidden}")
    }

    /// Telegram can leave out a caption only in a copy, which has no sender either.
    pub fn toggle_sender(&mut self) {
        self.hides_sender = !self.hides_sender;
        self.hides_caption &= self.hides_sender;
    }

    pub fn toggle_caption(&mut self) {
        self.hides_caption = !self.hides_caption;
        self.hides_sender |= self.hides_caption;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_caption_hides_the_sender_too() {
        let mut forward = Forward::default();
        forward.toggle_caption();
        assert!(forward.hides_sender && forward.hides_caption);
        forward.toggle_sender();
        assert!(!forward.hides_sender && !forward.hides_caption);
        forward.toggle_sender();
        assert!(forward.hides_sender && !forward.hides_caption);
    }
}
