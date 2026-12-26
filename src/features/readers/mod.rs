//! Who reacted to a message and who saw it: a line in the message menu, and the people it lists.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{self, MessageContent, MessageSender};
use tdlib_rs::functions;
use tdlib_rs::types::{AddedReactions, File, MessageSenderUser, MessageViewer};

use crate::components::avatar;
use crate::components::custom_emoji::CustomEmoji;
use crate::components::widgets::menu_button;
use crate::features::reactions::Symbol;
use crate::libs::emoji::as_picture;
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::{self, SharedStore};

const WIDTH: i32 = 380;
const HEIGHT: i32 = 480;
const AVATAR: i32 = 36;
const EMOJI: i32 = 24;
/// TDLib's largest page.
const PAGE: i32 = 100;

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
pub fn add_menu_line(popover: &gtk::Popover, items: &gtk::Box, (chat_id, message_id): (i64, i64)) {
    let (popover, items) = (popover.downgrade(), items.downgrade());
    glib::spawn_future_local(async move {
        let Some(known) = known(chat_id, message_id).await else {
            return;
        };
        let reacted = known.reactions.unwrap_or_default();
        if !known.has_viewers && reacted == 0 {
            return;
        }
        let (Some(popover), Some(items)) = (popover.upgrade(), items.upgrade()) else {
            return;
        };

        let icon = if reacted > 0 {
            "ggram-emoji-symbolic"
        } else {
            "ggram-eye-symbolic"
        };
        let (button, label) = menu_button(
            &popover,
            &line(reacted, None, known.is_played),
            Some(icon),
            "msg.readers",
            Some(&message_id.to_variant()),
        );
        items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        items.append(&button);
        if !known.has_viewers {
            return;
        }

        // The menu is open already, so the line is there while the server is asked.
        let is_empty = match viewers(chat_id, message_id).await {
            Ok(viewers) => {
                let count = viewers.len() as i32;
                label.set_label(&line(reacted, Some(count), known.is_played));
                reacted == 0 && count == 0
            }
            Err(_) => reacted == 0,
        };
        // An action's button takes its sensitivity from the action.
        if is_empty {
            button.set_action_name(None);
            button.set_sensitive(false);
        }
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

async fn viewers(chat_id: i64, message_id: i64) -> Result<Vec<MessageViewer>, TdError> {
    let request = functions::get_message_viewers(chat_id, message_id, client_id());
    let enums::MessageViewers::MessageViewers(viewers) = call(request).await?;
    Ok(viewers.viewers)
}

async fn added_reactions(
    chat_id: i64,
    message_id: i64,
    offset: String,
) -> Result<AddedReactions, TdError> {
    let request = functions::get_message_added_reactions(
        chat_id,
        message_id,
        None,
        offset,
        PAGE,
        client_id(),
    );
    let enums::AddedReactions::AddedReactions(page) = call(request).await?;
    Ok(page)
}

pub type OnPerson = Rc<dyn Fn(MessageSender)>;

/// The people with a reaction come first, then those who only saw the message.
struct People {
    store: SharedStore,
    chat_id: i64,
    message_id: i64,
    known: Known,
    dialog: glib::WeakRef<adw::Dialog>,
    stack: gtk::Stack,
    list: gtk::ListBox,
    on_person: OnPerson,
    /// Where the next page of reactions starts; `None` once everybody is listed.
    next: RefCell<Option<String>>,
    is_loading: Cell<bool>,
    reacted: RefCell<HashSet<i64>>,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: SharedStore,
    (chat_id, message_id): (i64, i64),
    on_person: OnPerson,
    on_error: impl Fn(String) + 'static,
) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        let Some(known) = known(chat_id, message_id).await else {
            return;
        };

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .valign(gtk::Align::Start)
            .margin_top(6)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&adw::Spinner::new(), Some("loading"));
        stack.add_named(&scrolled, Some("people"));

        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&stack));
        let title = match (known.reactions.unwrap_or_default(), known.is_played) {
            (1.., _) => gettext("Reactions"),
            (_, true) => gettext("Played by"),
            (_, false) => gettext("Viewed by"),
        };
        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(WIDTH)
            .content_height(HEIGHT)
            .child(&view)
            .build();

        let people = Rc::new(People {
            store,
            chat_id,
            message_id,
            known,
            dialog: dialog.downgrade(),
            stack,
            list,
            on_person,
            next: RefCell::new(Some(String::new())),
            is_loading: Cell::default(),
            reacted: RefCell::default(),
        });
        let on_error = Rc::new(on_error);
        scrolled.connect_edge_reached({
            let (people, on_error) = (Rc::downgrade(&people), on_error.clone());
            move |_, edge| {
                if edge == gtk::PositionType::Bottom
                    && let Some(people) = people.upgrade()
                {
                    glib::spawn_future_local(load(people, on_error.clone()));
                }
            }
        });
        // Alive as long as the dialog.
        let owned = people.clone();
        dialog.connect_closed(move |_| {
            let _ = &owned;
        });
        dialog.present(Some(&parent));
        load(people, on_error).await;
    });
}

async fn load(people: Rc<People>, on_error: Rc<impl Fn(String)>) {
    if people.is_loading.replace(true) {
        return;
    }
    if let Err(error) = people.load_page().await {
        on_error(error.to_string());
        if let Some(dialog) = people.dialog.upgrade() {
            dialog.close();
        }
    }
    people.is_loading.set(false);
}

impl People {
    async fn load_page(&self) -> Result<(), TdError> {
        let Some(offset) = self.next.take() else {
            return Ok(());
        };

        if self.known.reactions.is_some_and(|count| count > 0) {
            let page = added_reactions(self.chat_id, self.message_id, offset).await?;
            for reaction in page.reactions {
                self.reacted.borrow_mut().insert(id_of(&reaction.sender_id));
                let symbol = Symbol::of(&reaction.r#type);
                self.add(reaction.sender_id, reaction.date, symbol).await;
            }
            if !page.next_offset.is_empty() {
                self.stack.set_visible_child_name("people");
                self.next.replace(Some(page.next_offset));
                return Ok(());
            }
        }

        if self.known.has_viewers {
            for viewer in viewers(self.chat_id, self.message_id).await? {
                if !self.reacted.borrow().contains(&viewer.user_id) {
                    let user_id = viewer.user_id;
                    let sender = MessageSender::User(MessageSenderUser { user_id });
                    self.add(sender, viewer.view_date, None).await;
                }
            }
        }
        self.stack.set_visible_child_name("people");
        Ok(())
    }

    async fn add(&self, sender: MessageSender, date: i32, symbol: Option<Symbol>) {
        let (name, photo) = self.person(&sender).await;
        let row = adw::ActionRow::builder()
            .title(&name)
            .use_markup(false)
            .title_lines(1)
            .subtitle(format!(
                "{}, {}",
                format::format_day(date),
                format::format_time(date)
            ))
            .activatable(true)
            .build();
        let picture = adw::Avatar::new(AVATAR, Some(&name), true);
        avatar::bind(&picture, &Rc::default(), photo.as_ref());
        row.add_prefix(&picture);
        match symbol {
            Some(Symbol::Emoji(emoji)) => row.add_suffix(
                &gtk::Label::builder()
                    .label(as_picture(&emoji))
                    .css_classes(["title-3"])
                    .build(),
            ),
            Some(Symbol::Custom(id)) => {
                let emoji = CustomEmoji::new(EMOJI);
                emoji.show(id);
                row.add_suffix(emoji.root());
                // The picture's downloads go with the row.
                row.connect_destroy(move |_| emoji.clear());
            }
            None => {}
        }

        let (dialog, on_person) = (self.dialog.clone(), self.on_person.clone());
        row.connect_activated(move |_| {
            on_person(sender.clone());
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        self.list.append(&row);
    }

    /// The update with a new person can still be on its way to the store.
    async fn person(&self, sender: &MessageSender) -> (String, Option<File>) {
        {
            let store = self.store.borrow();
            let name = store.sender_name(sender);
            if !name.is_empty() {
                return (name, store.sender_photo(sender).cloned());
            }
        }
        match sender {
            MessageSender::User(user) => {
                match functions::get_user(user.user_id, client_id()).await {
                    Ok(enums::User::User(user)) => (
                        store::user_name(&user),
                        user.profile_photo.map(|photo| photo.small),
                    ),
                    Err(_) => Default::default(),
                }
            }
            MessageSender::Chat(chat) => {
                match functions::get_chat(chat.chat_id, client_id()).await {
                    Ok(enums::Chat::Chat(chat)) => {
                        let photo = store::chat_photo(&chat).cloned();
                        (chat.title, photo)
                    }
                    Err(_) => Default::default(),
                }
            }
        }
    }
}

/// Chats have negative ids, so they never meet a user's.
fn id_of(sender: &MessageSender) -> i64 {
    match sender {
        MessageSender::User(user) => user.user_id,
        MessageSender::Chat(chat) => chat.chat_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_line() {
        assert_eq!(line(0, Some(0), false), "Nobody viewed it");
        assert_eq!(line(0, Some(3), false), "3 views");
        assert_eq!(line(0, Some(1), true), "1 play");
        assert_eq!(line(2, Some(5), false), "2/5 reacted");
        assert_eq!(line(2, None, false), "2 reactions");
        // One person can leave several reactions.
        assert_eq!(line(3, Some(1), false), "3 reactions");
    }
}
