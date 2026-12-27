//! Who reacted to a message and who saw it: a line in the message menu, and beside it the
//! people.

mod people;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::glib;
use tdlib_rs::enums::{self, MessageContent};
use tdlib_rs::functions;

use crate::components::faces;
use crate::components::widgets::menu_item;
use crate::libs::format;
use crate::libs::tdlib::client_id;
use people::People;

const FACE: i32 = 20;

/// What TDLib tells about a message.
#[derive(Clone, Copy)]
struct Known {
    /// `None` where the people who reacted aren't told.
    reactions: Option<i32>,
    has_viewers: bool,
    /// Voice and video messages count who played them.
    is_played: bool,
}

/// Fills in the menu's last line once TDLib has answered; nothing shows if there is nothing to tell.
pub fn add_menu_line(menu: &gtk::Popover, items: &gtk::Box, (chat_id, message_id): (i64, i64)) {
    let (menu, items) = (menu.downgrade(), items.downgrade());
    glib::spawn_future_local(async move {
        let Some(known) = known(chat_id, message_id).await else {
            return;
        };
        let reacted = known.reactions.unwrap_or_default();
        if !known.has_viewers && reacted == 0 {
            return;
        }

        let icon = if reacted > 0 {
            "ggram-emoji-symbolic"
        } else {
            "ggram-eye-symbolic"
        };
        // The menu is open already, so the line is there while the server is asked.
        let (button, label) = menu_item(&line(reacted, None, known.is_played), Some(icon));
        button.set_sensitive(false);
        {
            let Some(items) = items.upgrade() else {
                return;
            };
            items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            // The people hang on it: a button would take the clicks on what hangs on itself.
            let holder = gtk::Box::default();
            button.set_hexpand(true);
            holder.append(&button);
            items.append(&holder);
        }

        let (people, first) = People::load(chat_id, message_id, known).await;
        let (Some(menu), Some(items)) = (menu.upgrade(), items.upgrade()) else {
            return;
        };
        let viewed = people.viewer_count();
        let text = match first.as_slice() {
            [person] if reacted == 0 => person.face.name.clone(),
            _ => line(reacted, viewed, known.is_played),
        };
        label.set_label(&text);
        if first.is_empty() {
            return;
        }

        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let photos = faces::stack();
        faces::fill(&photos, &people::faces_of(&first), FACE);
        let arrow = gtk::Image::builder()
            .icon_name("ggram-forward-arrow-symbolic")
            .pixel_size(14)
            .build();
        if let Some(content) = label.parent().and_downcast::<gtk::Box>() {
            content.append(&photos);
            content.append(&arrow);
        }
        button.set_sensitive(true);
        people.attach(&button, &menu, &items, first);
    });
}

fn line(reacted: i32, viewed: Option<i32>, is_played: bool) -> String {
    match (reacted, viewed) {
        (0, None) => "…".into(),
        (0, Some(0)) if is_played => gettext("Nobody played it"),
        (0, Some(0)) => gettext("Nobody viewed it"),
        (0, Some(count)) if is_played => format::plays(count),
        (0, Some(count)) => format::views(count),
        (count, Some(viewed)) if viewed >= count => gettext("{reacted}/{viewed} reacted")
            .replace("{reacted}", &count.to_string())
            .replace("{viewed}", &viewed.to_string()),
        (count, _) => format::reactions(count),
    }
}

/// Both requests are answered without the network.
async fn known(chat_id: i64, message_id: i64) -> Option<Known> {
    let client_id = client_id();
    let enums::MessageProperties::MessageProperties(properties) =
        functions::get_message_properties(chat_id, message_id, client_id)
            .await
            .ok()?;
    let enums::Message::Message(message) =
        functions::get_message_locally(chat_id, message_id, client_id)
            .await
            .ok()?;

    let reactions = message
        .interaction_info
        .and_then(|info| info.reactions)
        .filter(|reactions| reactions.can_get_added_reactions)
        .map(|reactions| reactions.reactions.iter().map(|it| it.total_count).sum());
    Some(Known {
        reactions,
        has_viewers: properties.can_get_viewers,
        is_played: matches!(
            message.content,
            MessageContent::MessageVoiceNote(_) | MessageContent::MessageVideoNote(_)
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_line() {
        assert_eq!(line(0, Some(0), false), "Nobody viewed it");
        assert_eq!(line(0, Some(3), false), "3 views");
        assert_eq!(line(0, Some(2), true), "2 plays");
        assert_eq!(line(2, Some(5), false), "2/5 reacted");
        assert_eq!(line(2, None, false), "2 reactions");
        // One person can leave several reactions.
        assert_eq!(line(3, Some(1), false), "3 reactions");
    }
}
