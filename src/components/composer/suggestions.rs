//! What can finish the word at the cursor: commands of a bot after "/", people of a group
//! after "@", emoji after ":" and the user's own hashtags after "#".

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use relm4::adw;
use relm4::gtk::{self, gdk, glib, prelude::*};
use tdlib_rs::enums::{
    ChatMembers, ChatMembersFilter, EmojiKeywords, Hashtags, MessageSender, MessageTopic,
    TextEntityType, User as AnyUser,
};
use tdlib_rs::functions;
use tdlib_rs::types::{
    ChatMembersFilterMention, File, FormattedText, TextEntity, TextEntityTypeMentionName, User,
};

use crate::components::avatar;
use crate::features::bot::commands::Command;
use crate::libs::emoji::as_picture;
use crate::libs::tdlib::{self, call};
use crate::modules::preferences;
use crate::modules::store::user_name;

const MAX_PEOPLE: i32 = 30;
const MAX_EMOJI: usize = 30;
const MAX_HASHTAGS: i32 = 20;
const MAX_HEIGHT: i32 = 250;
const AVATAR_SIDE: i32 = 28;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Command,
    Person,
    Emoji,
    Hashtag,
}

/// The word that is being typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub kind: Kind,
    /// Without its first character.
    pub query: String,
    /// Where it begins, in characters.
    pub start: i32,
}

impl Word {
    /// `before` is all of the text up to the cursor.
    pub fn at_end_of(before: &str) -> Option<Self> {
        let word = before.rsplit(char::is_whitespace).next()?;
        let mut rest = word.chars();
        let kind = match rest.next()? {
            // Only a message that begins with a command is one.
            '/' if word.len() == before.len() => Kind::Command,
            '@' => Kind::Person,
            ':' => Kind::Emoji,
            '#' => Kind::Hashtag,
            _ => return None,
        };
        let query = rest.as_str();
        let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '@');
        query.chars().all(is_name).then(|| Self {
            kind,
            query: query.to_owned(),
            start: (before.chars().count() - word.chars().count()) as i32,
        })
    }
}

#[derive(Clone, Debug)]
pub enum Suggestion {
    Command(Command),
    Person(Person),
    Emoji { emoji: String, keyword: String },
    Hashtag(String),
}

#[derive(Clone, Debug)]
pub struct Person {
    user_id: i64,
    name: String,
    first_name: String,
    username: Option<String>,
    photo: Option<File>,
}

impl Person {
    pub fn of(user: &User) -> Self {
        let usernames = user.usernames.as_ref();
        Self {
            user_id: user.id,
            name: user_name(user),
            first_name: user.first_name.clone(),
            username: usernames.and_then(|names| names.active_usernames.first().cloned()),
            photo: user.profile_photo.as_ref().map(|photo| photo.small.clone()),
        }
    }

    /// Who has no username is mentioned by name.
    pub fn mention(&self) -> FormattedText {
        if let Some(username) = &self.username {
            return FormattedText {
                text: format!("@{username} "),
                entities: Vec::new(),
            };
        }
        let entity = TextEntity {
            offset: 0,
            length: self.first_name.encode_utf16().count() as i32,
            r#type: TextEntityType::MentionName(TextEntityTypeMentionName {
                user_id: self.user_id,
            }),
        };
        FormattedText {
            text: format!("{} ", self.first_name),
            entities: vec![entity],
        }
    }
}

pub fn matching(commands: &[Command], query: &str) -> Vec<Suggestion> {
    let query = query.to_lowercase();
    let is_match = |command: &&Command| {
        let name = command.text.trim_start_matches('/');
        name.to_lowercase().starts_with(&query)
    };
    let found = commands.iter().filter(is_match).cloned();
    found.map(Suggestion::Command).collect()
}

/// The members that a mention can start with `query`.
pub async fn search_people(
    chat_id: i64,
    query: String,
    topic_id: Option<MessageTopic>,
) -> Vec<User> {
    let filter = ChatMembersFilter::Mention(ChatMembersFilterMention { topic_id });
    let found = call(functions::search_chat_members(
        chat_id,
        query,
        MAX_PEOPLE,
        Some(filter),
        tdlib::client_id(),
    ))
    .await;
    let Ok(ChatMembers::ChatMembers(found)) = found else {
        return Vec::new();
    };
    let users = found.members.iter().filter_map(|m| match &m.member_id {
        MessageSender::User(user) => Some(user.user_id),
        MessageSender::Chat(_) => None,
    });
    users_of(users.collect()).await
}

/// From TDLib: the store may not have heard of them yet.
pub async fn users_of(ids: Vec<i64>) -> Vec<User> {
    let mut users = Vec::with_capacity(ids.len());
    for id in ids {
        if let Ok(AnyUser::User(user)) = call(functions::get_user(id, tdlib::client_id())).await {
            users.push(user);
        }
    }
    users
}

pub async fn search_emoji(query: String) -> Vec<Suggestion> {
    let languages = vec![preferences::app_language(), "en".to_owned()];
    let request = functions::search_emojis(query, languages, tdlib::client_id());
    let Ok(EmojiKeywords::EmojiKeywords(found)) = call(request).await else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let found = found.emoji_keywords.into_iter();
    found
        .filter(|it| seen.insert(it.emoji.clone()))
        .take(MAX_EMOJI)
        .map(|it| Suggestion::Emoji {
            emoji: it.emoji,
            keyword: it.keyword,
        })
        .collect()
}

/// Those that the user has written before.
pub async fn search_hashtags(prefix: String) -> Vec<Suggestion> {
    let request = functions::search_hashtags(prefix.clone(), MAX_HASHTAGS, tdlib::client_id());
    let Ok(Hashtags::Hashtags(found)) = call(request).await else {
        return Vec::new();
    };
    let found = found.hashtags.into_iter().filter(|tag| *tag != prefix);
    found.map(Suggestion::Hashtag).collect()
}

/// The bots whose usernames, or a word of their names, begin with `query`, then the others.
pub fn people(bots: &[User], others: &[User], query: &str, own_id: Option<i64>) -> Vec<Suggestion> {
    let query = query.to_lowercase();
    let is_match = |bot: &&User| {
        let name = user_name(bot).to_lowercase();
        let usernames = bot.usernames.iter().flat_map(|all| &all.active_usernames);
        let mut words = name.split_whitespace().map(str::to_owned);
        words.any(|word| word.starts_with(&query))
            || usernames
                .into_iter()
                .any(|name| name.to_lowercase().starts_with(&query))
    };
    let mut seen: HashSet<i64> = own_id.into_iter().collect();
    let users = bots.iter().filter(is_match).chain(others);
    users
        .filter(|user| !user.first_name.is_empty() && seen.insert(user.id))
        .map(|user| Suggestion::Person(Person::of(user)))
        .collect()
}

/// How a suggestion was picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Accept {
    /// A command is sent at once.
    Use,
    /// It goes into the text.
    Insert,
}

/// A list over the message box, which keeps the keyboard focus.
pub struct Suggestions {
    popover: gtk::Popover,
    list: gtk::ListBox,
    shown: Rc<RefCell<Vec<Suggestion>>>,
}

impl Suggestions {
    pub fn new(
        field: &impl IsA<gtk::Widget>,
        view: &gtk::TextView,
        on_accept: impl Fn(Suggestion, Accept) + 'static,
    ) -> Self {
        let list = gtk::ListBox::builder()
            .css_classes(["suggestions"])
            .selection_mode(gtk::SelectionMode::Browse)
            .can_focus(false)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_HEIGHT)
            .build();
        let popover = gtk::Popover::builder()
            .child(&scroller)
            .css_classes(["suggestions-popover"])
            .autohide(false)
            .can_focus(false)
            .has_arrow(false)
            .position(gtk::PositionType::Top)
            .build();
        popover.set_parent(field);
        popover.set_offset(0, -6);

        let shown: Rc<RefCell<Vec<Suggestion>>> = Rc::default();
        let accept = {
            let (popover, shown) = (popover.clone(), shown.clone());
            Rc::new(move |index: i32, how: Accept| {
                popover.popdown();
                let picked = shown.borrow().get(index as usize).cloned();
                if let Some(picked) = picked {
                    on_accept(picked, how);
                }
            })
        };
        let on_click = accept.clone();
        list.connect_row_activated(move |_, row| on_click(row.index(), Accept::Use));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (open, rows) = (popover.clone(), list.clone());
        keys.connect_key_pressed(move |_, key, _, state| {
            let modifiers = state & gtk::accelerator_get_default_mod_mask();
            if !open.is_visible() || !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            let index = rows.selected_row().map_or(0, |row| row.index());
            match key {
                gdk::Key::Up | gdk::Key::KP_Up => select(&rows, index - 1),
                gdk::Key::Down | gdk::Key::KP_Down => select(&rows, index + 1),
                gdk::Key::Return | gdk::Key::KP_Enter => accept(index, Accept::Use),
                gdk::Key::Tab => accept(index, Accept::Insert),
                gdk::Key::Escape => open.popdown(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        view.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let open = popover.clone();
        focus.connect_leave(move |_| open.popdown());
        view.add_controller(focus);

        Self {
            popover,
            list,
            shown,
        }
    }

    pub fn is_open(&self) -> bool {
        self.popover.is_visible()
    }

    pub fn hide(&self) {
        self.popover.popdown();
    }

    pub fn show(&self, suggestions: &[Suggestion]) {
        if suggestions.is_empty() {
            self.hide();
            return;
        }
        self.list.remove_all();
        for suggestion in suggestions {
            self.list.append(&row(suggestion));
        }
        self.shown.replace(suggestions.to_vec());
        select(&self.list, 0);
        if let Some(field) = self.popover.parent() {
            self.popover.set_size_request(field.width(), -1);
        }
        self.popover.popup();
    }
}

/// The popover is not a child of the message box in GTK's eyes: it has to go by hand.
impl Drop for Suggestions {
    fn drop(&mut self) {
        self.popover.unparent();
    }
}

/// Goes around at both ends.
pub(super) fn select(list: &gtk::ListBox, index: i32) {
    let count = list.observe_children().n_items() as i32;
    let Some(row) = list.row_at_index(index.rem_euclid(count.max(1))) else {
        return;
    };
    list.select_row(Some(&row));
    // The rows have no focus that would scroll the list.
    let scroller = list.ancestor(gtk::ScrolledWindow::static_type());
    let adjustment = scroller
        .and_downcast::<gtk::ScrolledWindow>()
        .map(|scroller| scroller.vadjustment());
    if let (Some(adjustment), Some(bounds)) = (adjustment, row.compute_bounds(list)) {
        let top = f64::from(bounds.y());
        adjustment.clamp_page(top, top + f64::from(bounds.height()));
    }
}

fn row(suggestion: &Suggestion) -> gtk::ListBoxRow {
    let content = gtk::Box::builder().spacing(8).build();
    let (title, detail) = match suggestion {
        Suggestion::Command(command) => (command.text.clone(), command.description.clone()),
        Suggestion::Person(person) => {
            let picture = adw::Avatar::new(AVATAR_SIDE, Some(&person.name), true);
            let bound: Rc<Cell<i32>> = Rc::default();
            avatar::bind(&picture, &bound, person.photo.as_ref());
            content.append(&picture);
            let username = person.username.as_ref();
            let detail = username.map_or(String::new(), |name| format!("@{name}"));
            (person.name.clone(), detail)
        }
        Suggestion::Emoji { emoji, keyword } => (as_picture(emoji), format!(":{keyword}")),
        Suggestion::Hashtag(tag) => (format!("#{tag}"), String::new()),
    };
    let title = gtk::Label::builder()
        .label(title)
        .css_classes(["heading"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let detail = gtk::Label::builder()
        .label(detail)
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .single_line_mode(true)
        .xalign(0.0)
        .hexpand(true)
        .build();
    content.append(&title);
    content.append(&detail);
    gtk::ListBoxRow::builder()
        .child(&content)
        .can_focus(false)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(before: &str) -> Option<(Kind, String, i32)> {
        Word::at_end_of(before).map(|word| (word.kind, word.query, word.start))
    }

    #[test]
    fn a_command_starts_the_message() {
        assert_eq!(word("/"), Some((Kind::Command, String::new(), 0)));
        assert_eq!(word("/sta"), Some((Kind::Command, "sta".into(), 0)));
        assert_eq!(word("see /sta"), None);
        assert_eq!(word("/start now"), None);
        assert_eq!(word("/usr/bin"), None);
    }

    #[test]
    fn a_mention_may_be_anywhere() {
        assert_eq!(word("привіт @ол"), Some((Kind::Person, "ол".into(), 7)));
        assert_eq!(word("a\n@"), Some((Kind::Person, String::new(), 2)));
        assert_eq!(word("me@example"), None);
        assert_eq!(word("@anna, "), None);
        assert_eq!(word(""), None);
    }

    #[test]
    fn an_emoji_and_a_hashtag_start_a_word() {
        assert_eq!(word("ну :сер"), Some((Kind::Emoji, "сер".into(), 3)));
        assert_eq!(word("10:30"), None);
        assert_eq!(word(":)"), None);
        assert_eq!(word("a #ка"), Some((Kind::Hashtag, "ка".into(), 2)));
    }

    #[test]
    fn who_has_no_username_is_mentioned_by_name() {
        let person = |username: Option<&str>| Person {
            user_id: 7,
            name: "Олена К.".into(),
            first_name: "Олена".into(),
            username: username.map(Into::into),
            photo: None,
        };
        assert_eq!(person(Some("lena")).mention().text, "@lena ");
        let mention = person(None).mention();
        assert_eq!(mention.text, "Олена ");
        assert_eq!(mention.entities[0].length, 5);
    }
}

#[cfg(all(test, feature = "bench"))]
mod people_tests {
    use tdlib_rs::types::Usernames;

    use super::*;
    use crate::bench::fixtures;

    #[test]
    fn bots_come_first_and_once() {
        let user = |id: i64, name: &str, username: &str| {
            let mut user = fixtures::user(id);
            user.first_name = name.into();
            user.usernames = Some(Usernames {
                active_usernames: vec![username.into()],
                ..Default::default()
            });
            user
        };
        let bots = [user(1, "GIF Search", "gif"), user(2, "Wikipedia", "wiki")];
        let others = [
            user(3, "Ґіг", "gig"),
            user(1, "GIF Search", "gif"),
            user(9, "Me", "gin"),
        ];
        let names = |query: &str| -> Vec<i64> {
            let found = people(&bots, &others, query, Some(9));
            let ids = found.iter().map(|it| match it {
                Suggestion::Person(person) => person.user_id,
                _ => 0,
            });
            ids.collect()
        };
        assert_eq!(names("Gi"), [1, 3]);
        assert_eq!(names("sea"), [1, 3]);
        assert_eq!(names("wi"), [2, 3, 1]);
    }
}
