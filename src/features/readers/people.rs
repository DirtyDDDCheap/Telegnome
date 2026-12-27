use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, glib};
use tdlib_rs::enums;
use tdlib_rs::functions;
use tdlib_rs::types::{AddedReactions, MessageViewer};

use super::Known;
use crate::components::avatar;
use crate::components::custom_emoji::CustomEmoji;
use crate::components::faces::{Face, MAX_FACES};
use crate::features::members::id_of;
use crate::features::reactions::Symbol;
use crate::libs::emoji::as_picture;
use crate::libs::format;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store;

const WIDTH: i32 = 260;
const MAX_HEIGHT: i32 = 340;
const AVATAR: i32 = 32;
const EMOJI: i32 = 20;
/// TDLib's largest page.
const PAGE: i32 = 100;
/// Time to move the pointer from the line over to the people.
const CLOSE_DELAY: Duration = Duration::from_millis(300);
/// Puts the last person level with the line, which sits this much above the end of its card
/// and of the people's (`menu.css`).
const LEVEL: i32 = 18;

pub struct Person {
    /// Chats have negative ids, so they never meet a user's.
    id: i64,
    pub face: Face,
    date: i32,
    symbol: Option<Symbol>,
}

/// The people with a reaction come first, then those who only saw the message.
pub struct People {
    chat_id: i64,
    message_id: i64,
    has_reactions: bool,
    /// `None` where TDLib doesn't tell them.
    viewers: Option<Vec<MessageViewer>>,
    /// Where the next page of reactions starts; `None` while one loads and once all are here.
    next: RefCell<Option<String>>,
    reacted: RefCell<HashSet<i64>>,
}

impl People {
    /// With the first page.
    pub async fn load(chat_id: i64, message_id: i64, known: Known) -> (Self, Vec<Person>) {
        let viewers = if known.has_viewers {
            viewers(chat_id, message_id).await.ok()
        } else {
            None
        };
        let people = Self {
            chat_id,
            message_id,
            has_reactions: known.reactions.is_some_and(|count| count > 0),
            viewers,
            next: RefCell::new(Some(String::new())),
            reacted: RefCell::default(),
        };
        let first = people.next_page().await;
        (people, first)
    }

    pub fn viewer_count(&self) -> Option<i32> {
        let count = self.viewers.as_ref()?.len();
        i32::try_from(count).ok()
    }

    async fn next_page(&self) -> Vec<Person> {
        let Some(offset) = self.next.take() else {
            return Vec::new();
        };

        let mut people = Vec::new();
        if self.has_reactions
            && let Ok(page) = added_reactions(self.chat_id, self.message_id, offset).await
        {
            for reaction in page.reactions {
                let id = id_of(&reaction.sender_id);
                self.reacted.borrow_mut().insert(id);
                people.push(Person {
                    id,
                    face: face(id).await,
                    date: reaction.date,
                    symbol: Symbol::of(&reaction.r#type),
                });
            }
            if !page.next_offset.is_empty() {
                self.next.replace(Some(page.next_offset));
                return people;
            }
        }
        for viewer in self.viewers.iter().flatten() {
            if !self.reacted.borrow().contains(&viewer.user_id) {
                people.push(Person {
                    id: viewer.user_id,
                    face: face(viewer.user_id).await,
                    date: viewer.view_date,
                    symbol: None,
                });
            }
        }
        people
    }

    /// Opens the people beside the menu's line, when the pointer is on it or it is activated.
    pub fn attach(
        self,
        line: &gtk::Button,
        menu: &gtk::Popover,
        items: &gtk::Box,
        first: Vec<Person>,
    ) {
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_HEIGHT)
            .width_request(WIDTH)
            .child(&list)
            .build();
        let card = gtk::Box::builder()
            .css_classes(["menu-card", "menu-items"])
            .build();
        card.append(&scrolled);
        // The menu around it holds the grab and closes both.
        let submenu = gtk::Popover::builder()
            .child(&card)
            .has_arrow(false)
            .autohide(false)
            .position(gtk::PositionType::Right)
            .valign(gtk::Align::End)
            .css_classes(["message-menu"])
            .build();
        submenu.set_offset(0, LEVEL);
        if let Some(holder) = line.parent() {
            submenu.set_parent(&holder);
        }
        let shown = line.downgrade();
        submenu.connect_visible_notify(move |submenu| {
            let Some(line) = shown.upgrade() else {
                return;
            };
            if submenu.is_visible() {
                line.add_css_class("open");
            } else {
                line.remove_css_class("open");
            }
        });
        line.update_property(&[gtk::accessible::Property::HasPopup(true)]);

        let menu = menu.downgrade();
        for person in first {
            list.append(&row(person, &menu));
        }
        let people = Rc::new(self);
        let (rows, loading_menu) = (list.downgrade(), menu.clone());
        scrolled.connect_edge_reached(move |_, edge| {
            if edge != gtk::PositionType::Bottom {
                return;
            }
            let (people, rows, menu) = (people.clone(), rows.clone(), loading_menu.clone());
            glib::spawn_future_local(async move {
                for person in people.next_page().await {
                    let Some(list) = rows.upgrade() else {
                        return;
                    };
                    list.append(&row(person, &menu));
                }
            });
        });

        open_on_hover(line, items, &submenu, &card);
        open_on_keys(line, &submenu, &list);
    }
}

fn open_on_hover(line: &gtk::Button, items: &gtk::Box, submenu: &gtk::Popover, card: &gtk::Box) {
    let on_line = gtk::EventControllerMotion::new();
    let opening = submenu.downgrade();
    on_line.connect_enter(move |_, _, _| {
        if let Some(submenu) = opening.upgrade() {
            submenu.popup();
        }
    });
    line.add_controller(on_line.clone());
    let on_card = gtk::EventControllerMotion::new();
    card.add_controller(on_card.clone());

    let on_items = gtk::EventControllerMotion::new();
    let (closing, is_waiting) = (submenu.downgrade(), Rc::new(Cell::new(false)));
    on_items.connect_motion(move |_, _, _| {
        if on_line.contains_pointer() || is_waiting.replace(true) {
            return;
        }
        let (on_line, on_card) = (on_line.clone(), on_card.clone());
        let (closing, is_waiting) = (closing.clone(), is_waiting.clone());
        glib::timeout_add_local_once(CLOSE_DELAY, move || {
            is_waiting.set(false);
            if !on_line.contains_pointer()
                && !on_card.contains_pointer()
                && let Some(submenu) = closing.upgrade()
            {
                submenu.popdown();
            }
        });
    });
    items.add_controller(on_items);
}

fn open_on_keys(line: &gtk::Button, submenu: &gtk::Popover, list: &gtk::Box) {
    let open = {
        let (submenu, list) = (submenu.downgrade(), list.downgrade());
        move || {
            if let (Some(submenu), Some(list)) = (submenu.upgrade(), list.upgrade()) {
                submenu.popup();
                list.child_focus(gtk::DirectionType::TabForward);
            }
        }
    };
    line.connect_clicked({
        let open = open.clone();
        move |_| open()
    });
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gdk::Key::Right {
            return glib::Propagation::Proceed;
        }
        open();
        glib::Propagation::Stop
    });
    line.add_controller(keys);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (closing, line) = (submenu.downgrade(), line.downgrade());
    keys.connect_key_pressed(move |_, key, _, _| {
        if !matches!(key, gdk::Key::Left | gdk::Key::Escape) {
            return glib::Propagation::Proceed;
        }
        if let (Some(submenu), Some(line)) = (closing.upgrade(), line.upgrade()) {
            line.grab_focus();
            submenu.popdown();
        }
        glib::Propagation::Stop
    });
    submenu.add_controller(keys);
}

fn row(person: Person, menu: &glib::WeakRef<gtk::Popover>) -> gtk::Button {
    let Person {
        id,
        face,
        date,
        symbol,
    } = person;
    let picture = adw::Avatar::new(AVATAR, Some(&face.name), true);
    avatar::bind(&picture, &Rc::default(), face.photo.as_ref());
    let name = gtk::Label::builder()
        .label(&face.name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let when = gtk::Label::builder()
        .label(format!(
            "{}, {}",
            format::format_day(date),
            format::format_time(date)
        ))
        .xalign(0.0)
        .css_classes(["caption", "dim-label"])
        .build();
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    texts.append(&name);
    texts.append(&when);
    let content = gtk::Box::builder().spacing(12).build();
    content.append(&picture);
    content.append(&texts);
    match symbol {
        Some(Symbol::Emoji(emoji)) => content.append(
            &gtk::Label::builder()
                .label(as_picture(&emoji))
                .css_classes(["person-reaction"])
                .build(),
        ),
        Some(Symbol::Custom(id)) => {
            let emoji = CustomEmoji::new(EMOJI);
            emoji.show(id);
            content.append(emoji.root());
            // The picture's downloads go with the row.
            content.connect_destroy(move |_| emoji.clear());
        }
        None => {}
    }

    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "menu-item", "menu-person"])
        .build();
    // The target goes first: GtkActionable warns on a type mismatch otherwise.
    button.set_action_target_value(Some(&id.to_variant()));
    button.set_action_name(Some("msg.person"));
    let menu = menu.clone();
    button.connect_clicked(move |_| {
        if let Some(menu) = menu.upgrade() {
            menu.popdown();
        }
    });
    button
}

/// One person can leave several reactions.
pub fn faces_of(people: &[Person]) -> Vec<Face> {
    let mut seen = HashSet::new();
    people
        .iter()
        .filter(|person| seen.insert(person.id))
        .take(MAX_FACES)
        .map(|person| person.face.clone())
        .collect()
}

/// Answered without the network. The update with a new person can still be on its way to the
/// store, so TDLib is asked.
async fn face(id: i64) -> Face {
    if id > 0 {
        match functions::get_user(id, client_id()).await {
            Ok(enums::User::User(user)) => Face {
                name: store::user_name(&user),
                photo: user.profile_photo.map(|photo| photo.small),
            },
            Err(_) => Face::default(),
        }
    } else {
        match functions::get_chat(id, client_id()).await {
            Ok(enums::Chat::Chat(chat)) => Face {
                photo: store::chat_photo(&chat).cloned(),
                name: chat.title,
            },
            Err(_) => Face::default(),
        }
    }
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
