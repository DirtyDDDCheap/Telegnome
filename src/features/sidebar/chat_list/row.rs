use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{gio, pango};
use relm4::typed_view::list::RelmListItem;
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::types::Chat;

use crate::components::badge::Badge;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::classes::Classes;
use crate::components::custom_emoji;
use crate::components::folder_tags::FolderTags;
use crate::components::name_tag;
use crate::components::new_row::{self, part};
use crate::components::receipt;
use crate::components::thumbnail::Thumbnail;
use crate::components::topic_icon::{TopicIcon, TopicMark};
use crate::components::widgets::{MenuEntry, add_context_menu_with, fill_menu};
use crate::features::chat_removal;
use crate::features::folder_editor::membership;
use crate::features::media::{self, ListPicture};
use crate::features::mute;
use crate::features::sidebar::archive;
use crate::features::sidebar::row_actions::{RowState, fill_row_menu};
use crate::libs::format::format_date;
use crate::libs::frame_log;
use crate::modules::communities;
use crate::modules::folder_tags::FolderTag;
use crate::modules::identity::Special;
use crate::modules::message_body::{self, Receipt};
use crate::modules::notice;
use crate::modules::store::{self, Store};

const THUMBNAIL_SIZE: i32 = 36;
const TOPIC_ICON_SIZE: i32 = 36;
/// Of a name that shares its line with the preview.
const AUTHOR_CHARS: i32 = 14;
/// As pale as a dim label.
const QUIET_ALPHA: u16 = 36_000;

pub(in crate::features::sidebar) struct ChatRow {
    pub(in crate::features::sidebar) id: i64,
    pub(in crate::features::sidebar) order: i64,
    pub(in crate::features::sidebar) tile: ChatTileData,
    /// "You" or a group member's first name, or "Draft", highlighted on a line above the preview.
    pub(in crate::features::sidebar) preview_author: Option<String>,
    /// That of the last message, or the first of its album, shown before the preview text.
    pub(in crate::features::sidebar) picture: Option<ListPicture>,
    pub(in crate::features::sidebar) is_typing: bool,
    pub(in crate::features::sidebar) is_draft: bool,
    /// What became of the last message, when the user sent it.
    pub(in crate::features::sidebar) receipt: Receipt,
    /// The time of the last message.
    pub(in crate::features::sidebar) date: String,
    pub(in crate::features::sidebar) unread_count: i32,
    /// Muted chats get a grey unread badge.
    pub(in crate::features::sidebar) is_muted: bool,
    pub(in crate::features::sidebar) is_pinned: bool,
    pub(in crate::features::sidebar) is_archived: bool,
    /// The row is in the list of a folder.
    pub(in crate::features::sidebar) is_in_folder: bool,
    /// Marked as unread by hand: a dot instead of a count.
    pub(in crate::features::sidebar) is_marked_unread: bool,
    /// The last items of its menu.
    pub(in crate::features::sidebar) removal: Rc<[MenuEntry]>,
    pub(in crate::features::sidebar) has_mention: bool,
    pub(in crate::features::sidebar) has_reaction: bool,
    /// Set when the row is a topic of a group instead of a chat.
    pub(in crate::features::sidebar) topic: Option<TopicPart>,
    /// The other folders the chat is in.
    pub(in crate::features::sidebar) tags: Vec<FolderTag>,
    /// The row stands for all chats of a community.
    is_community: bool,
    /// The bytes of the preview that are paler than the rest, in the archive's row.
    quiet: Option<Vec<(u32, u32)>>,
    /// Set when the menu isn't that of a chat.
    pub(in crate::features::sidebar) menu: Option<Rc<[MenuEntry]>>,
}

#[derive(PartialEq)]
pub(in crate::features::sidebar) struct TopicPart {
    pub(in crate::features::sidebar) mark: TopicMark,
    pub(in crate::features::sidebar) is_closed: bool,
}

impl ChatRow {
    /// `activity` is what someone does in the chat right now, "typing" for one.
    pub(in crate::features::sidebar) fn of(
        store: &Store,
        chat: &Chat,
        order: i64,
        is_pinned: bool,
        activity: Option<String>,
    ) -> Self {
        let last_message = chat.last_message.as_ref();
        let album = last_message.map_or_else(Vec::new, |last| store.albums.ending_with(last));
        let notice = last_message.and_then(|m| notice::of(store, m));
        let draft = store::draft_text(chat).filter(|_| activity.is_none());
        let (preview_author, preview, receipt, date) = match draft {
            Some((text, date)) => (
                Some(gettext("Draft")),
                Some(message_body::two_line_snippet(text)),
                Receipt::None,
                format_date(date),
            ),
            None => (
                last_message
                    .filter(|_| notice.is_none())
                    .and_then(|m| store.preview_author(chat, m)),
                last_message.map(|_| {
                    let text = notice.unwrap_or_else(|| media::album_text(&album));
                    message_body::two_line_snippet(&text)
                }),
                last_message.map_or(Receipt::None, |m| message_body::receipt(chat, m)),
                last_message
                    .map(|m| format_date(m.date))
                    .unwrap_or_default(),
            ),
        };

        let is_typing = activity.is_some();
        let subtitle = activity
            .map(message_body::plain)
            .or(preview)
            .unwrap_or_default();
        let picture = album
            .iter()
            .filter(|_| draft.is_none() && !is_typing)
            .find_map(|m| media::list_picture(&m.content, THUMBNAIL_SIZE));
        Self {
            id: chat.id,
            order,
            tile: ChatTileData {
                places: custom_emoji::places_in(&subtitle),
                subtitle: subtitle.text,
                ..ChatTileData::from_chat(store, chat, true)
            },
            has_mention: chat.unread_mention_count > 0,
            has_reaction: chat.unread_reaction_count > 0,
            is_typing,
            is_draft: draft.is_some(),
            preview_author,
            picture,
            receipt,
            date,
            unread_count: chat.unread_count,
            is_muted: store.is_muted(chat),
            is_pinned,
            is_archived: store::list_order(chat, &TdChatList::Archive) != 0,
            is_in_folder: false,
            is_marked_unread: chat.is_marked_as_unread,
            removal: chat_removal::menu_entries(store, chat).into(),
            topic: None,
            tags: Vec::new(),
            is_community: false,
            quiet: None,
            menu: None,
        }
    }

    /// One row for the chats of a community that the list has; `None` when it has none of them.
    pub(super) fn of_community(store: &Store, id: i64, list: &TdChatList) -> Option<Self> {
        let community = store.communities.get(id)?;
        let info = store.communities.full(id)?;
        let is_listed = |chat: &&Chat| {
            store::list_order(chat, list) != 0 && !store.removed_chats.contains(&chat.id)
        };
        let chats: Vec<&Chat> = info
            .chats
            .iter()
            .filter_map(|chat| store.chats.get(&chat.chat_id))
            .filter(is_listed)
            .collect();
        let date = |chat: &Chat| chat.last_message.as_ref().map(|message| message.date);
        let latest = chats.iter().max_by_key(|chat| date(chat))?;
        let order = chats
            .iter()
            .map(|chat| store::list_order(chat, list))
            .max()?;
        let is_pinned = chats.iter().any(|chat| store::is_pinned(chat, list));
        let is_unread = |chat: &&&Chat| chat.unread_count > 0 || chat.is_marked_as_unread;
        let has_unread = chats.iter().any(|chat| is_unread(&chat));

        let row = Self::of(store, latest, order, is_pinned, store.chat_activity(latest));
        let preview_author = if row.is_draft {
            row.preview_author
        } else {
            Some(store.display_title(latest))
        };
        Some(Self {
            id: communities::row_id(id),
            tile: ChatTileData {
                title: community.name.clone(),
                photo: community.photo.as_ref().map(|photo| photo.small.clone()),
                special: None,
                identity: None,
                is_online: false,
                ..row.tile
            },
            preview_author,
            unread_count: chats.iter().map(|chat| chat.unread_count).sum(),
            is_marked_unread: has_unread,
            is_muted: chats
                .iter()
                .filter(|chat| !has_unread || is_unread(chat))
                .all(|chat| store.is_muted(chat)),
            has_mention: chats.iter().any(|chat| chat.unread_mention_count > 0),
            has_reaction: chats.iter().any(|chat| chat.unread_reaction_count > 0),
            is_community: true,
            menu: Some(community_menu(id, store.communities.is_muted(id)).into()),
            ..row
        })
    }

    /// The archive's row, above all chats; `None` while it is empty.
    pub(super) fn of_archive(store: &Store) -> Option<Self> {
        let (names, quiet) = archive::names(store)?;
        Some(Self {
            id: archive::ROW_ID,
            order: i64::MAX,
            tile: ChatTileData {
                title: Special::Archive.name(),
                subtitle: names,
                special: Some(Special::Archive),
                ..ChatTileData::default()
            },
            preview_author: None,
            picture: None,
            is_typing: false,
            is_draft: false,
            receipt: Receipt::None,
            date: String::new(),
            unread_count: store.unread_count(&TdChatList::Archive),
            is_muted: true,
            is_pinned: true,
            is_archived: false,
            is_in_folder: false,
            is_marked_unread: false,
            removal: Rc::default(),
            has_mention: false,
            has_reaction: false,
            topic: None,
            tags: Vec::new(),
            is_community: false,
            quiet: Some(quiet),
            menu: Some(archive::menu().into()),
        })
    }

    /// Whether both have the same place in the list and the same look. `==` compares only the
    /// chats, as the list needs it.
    pub(in crate::features::sidebar) fn is_drawn_as(&self, other: &Self) -> bool {
        let Self {
            id,
            order,
            tile,
            preview_author,
            picture,
            is_typing,
            is_draft,
            receipt,
            date,
            unread_count,
            is_muted,
            is_pinned,
            is_archived,
            is_in_folder,
            is_marked_unread,
            removal,
            has_mention,
            has_reaction,
            topic,
            tags,
            is_community,
            quiet,
            menu,
        } = self;
        (*id, *order, *unread_count) == (other.id, other.order, other.unread_count)
            && (*is_typing, *is_draft, *is_muted)
                == (other.is_typing, other.is_draft, other.is_muted)
            && (*is_pinned, *is_archived) == (other.is_pinned, other.is_archived)
            && (*is_marked_unread, *is_community) == (other.is_marked_unread, other.is_community)
            && (*has_mention, *has_reaction) == (other.has_mention, other.has_reaction)
            && *is_in_folder == other.is_in_folder
            && *receipt == other.receipt
            && *date == other.date
            && *tile == other.tile
            && *preview_author == other.preview_author
            && *picture == other.picture
            && *removal == other.removal
            && *topic == other.topic
            && *tags == other.tags
            && *quiet == other.quiet
            && *menu == other.menu
    }

    pub(in crate::features::sidebar) fn has_unread(&self) -> bool {
        self.unread_count > 0 || self.is_marked_unread
    }
}

fn paler(parts: &[(u32, u32)]) -> pango::AttrList {
    let list = pango::AttrList::new();
    for &(start, end) in parts {
        let mut alpha = pango::AttrInt::new_foreground_alpha(QUIET_ALPHA);
        alpha.set_start_index(start);
        alpha.set_end_index(end);
        list.insert(alpha);
    }
    list
}

fn community_menu(id: i64, is_muted: bool) -> Vec<MenuEntry> {
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(id.into()),
    };
    let mute = if is_muted {
        gettext("Unmute")
    } else {
        gettext("Mute")
    };
    vec![
        entry(mute, "community.mute"),
        entry(gettext("Ungroup"), "community.ungroup"),
    ]
}

impl PartialEq for ChatRow {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for ChatRow {}

impl PartialOrd for ChatRow {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ChatRow {
    fn cmp(&self, other: &Self) -> Ordering {
        other.order.cmp(&self.order)
    }
}

pub struct ChatRowWidgets {
    tile: ChatTile,
    /// Made for the first topic: the rows of chats have none.
    topic: Option<TopicIcon>,
    /// Made for the first chat with tags: most users have none.
    tags: Option<FolderTags>,
    lock: gtk::Image,
    mute: gtk::Image,
    receipt: gtk::Image,
    date: gtk::Label,
    preview_author: gtk::Label,
    thumbnail: Thumbnail,
    badge: Badge,
    mention: Badge,
    reaction: gtk::Image,
    menu: Rc<RefCell<RowMenu>>,
}

/// What the row's menu offers. The entries are made when it opens: most rows only pass by.
#[derive(Default)]
enum RowMenu {
    #[default]
    Empty,
    Chat(i64, RowState, Rc<[MenuEntry]>),
    Other(Rc<[MenuEntry]>),
}

impl RowMenu {
    fn fill(&self, menu: &gio::Menu) {
        match self {
            Self::Empty => menu.remove_all(),
            Self::Chat(chat_id, state, removal) => fill_row_menu(menu, *chat_id, *state, removal),
            Self::Other(entries) => fill_menu(menu, entries),
        }
    }
}

impl RelmListItem for ChatRow {
    type Root = gtk::Box;
    type Widgets = ChatRowWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, ChatRowWidgets) {
        let tile = ChatTile::new(TileLayout {
            avatar_size: 54,
            row_spacing: 2,
            has_subtitle: true,
            is_heading: true,
            has_online_dot: true,
        });
        tile.reserve_two_lines();

        let mute = gtk::Image::builder()
            .icon_name("ggram-muted-symbolic")
            .pixel_size(16)
            .css_classes(["dim-label"])
            .build();
        let lock = gtk::Image::builder()
            .icon_name("ggram-lock-symbolic")
            .pixel_size(14)
            .css_classes(["dim-label"])
            .visible(false)
            .build();
        tile.add_after_title(&lock);
        tile.add_after_title(&mute);
        let date = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        let receipt = receipt::image();
        receipt.add_css_class("dim-label");
        let sent = part().spacing(3).build();
        sent.append(&receipt);
        sent.append(&date);
        tile.add_title_end(&sent);

        let preview_author = gtk::Label::builder()
            .css_classes(["accent"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let thumbnail = Thumbnail::sized(THUMBNAIL_SIZE);
        thumbnail.root.set_valign(gtk::Align::Start);
        thumbnail.root.set_margin_top(2);
        thumbnail.root.set_margin_end(4);
        tile.add_subtitle_start(&thumbnail.root);
        tile.add_above_subtitle(&preview_author);
        let mention = Badge::default();
        mention.set_label("@");
        mention.set_valign(gtk::Align::End);
        mention.set_margin_start(4);
        let reaction = gtk::Image::builder()
            .icon_name("emote-love-symbolic")
            .css_classes(["unread-badge", "reaction"])
            .valign(gtk::Align::End)
            .margin_start(4)
            .build();
        let badge = Badge::default();
        badge.set_valign(gtk::Align::End);
        badge.set_margin_start(4);
        tile.add_subtitle_end(&mention);
        tile.add_subtitle_end(&reaction);
        tile.add_subtitle_end(&badge);

        let menu: Rc<RefCell<RowMenu>> = Rc::default();
        let model = gio::Menu::new();
        let (offered, filled) = (menu.clone(), model.clone());
        let row = tile.root.downgrade();
        let _ = add_context_menu_with(
            &tile.root,
            &model,
            move |_, _| offered.borrow().fill(&filled),
            move |menu| {
                let chat_id = row.upgrade().and_then(|row| name_tag::id(&row));
                mute::attach_to(menu, "chat.mute", chat_id);
                mute::attach_to(menu, "topic.mute", None);
                membership::attach_to(menu, "chat.folders", chat_id);
            },
        );

        (
            tile.root.clone(),
            ChatRowWidgets {
                tile,
                topic: None,
                tags: None,
                lock,
                mute,
                receipt,
                date,
                preview_author,
                thumbnail,
                badge,
                mention,
                reaction,
                menu,
            },
        )
    }

    fn bind(&mut self, widgets: &mut ChatRowWidgets, root: &mut gtk::Box) {
        let _step = frame_log::step("chat row");
        new_row::enter_quietly(root);
        // Files dropped on the list find their chat by it.
        name_tag::set(root, self.id.to_string());
        widgets.tile.bind(&self.tile);
        self.bind_topic(widgets);
        if self.is_community {
            widgets.tile.avatar.add_css_class("community-avatar");
        } else {
            widgets.tile.avatar.remove_css_class("community-avatar");
        }
        widgets.mention.set_visible(self.has_mention);
        widgets.mention.put_css_classes(if self.is_muted {
            &["unread-badge", "mention", "muted"]
        } else {
            &["unread-badge", "mention"]
        });
        widgets.reaction.set_visible(self.has_reaction);
        widgets.reaction.put_css_classes(if self.is_muted {
            &["unread-badge", "reaction", "muted"]
        } else {
            &["unread-badge", "reaction"]
        });
        if self.quiet.is_some() {
            widgets.tile.avatar.add_css_class("archive-avatar");
        } else {
            widgets.tile.avatar.remove_css_class("archive-avatar");
        }
        widgets
            .mute
            .set_visible(self.is_muted && self.quiet.is_none());
        receipt::show(&widgets.receipt, self.receipt);
        widgets.date.set_label(&self.date);
        let author = self.preview_author.as_deref().filter(|_| !self.is_typing);
        let has_tags = !self.tags.is_empty();
        widgets.preview_author.set_label(&match author {
            Some(author) if has_tags => format!("{author}:"),
            author => author.unwrap_or_default().to_owned(),
        });
        let author_chars = if has_tags { AUTHOR_CHARS } else { -1 };
        widgets.preview_author.set_max_width_chars(author_chars);
        self.bind_tags(widgets);
        widgets.preview_author.set_visible(author.is_some());
        widgets
            .tile
            .subtitle
            .set_lines(if author.is_some() || has_tags { 1 } else { 2 });
        widgets.preview_author.put_css_classes(if self.is_draft {
            &["draft"]
        } else {
            &["accent"]
        });
        widgets.thumbnail.show_list_picture(self.picture.as_ref());
        widgets
            .tile
            .subtitle
            .put_css_classes(match (&self.quiet, self.is_typing) {
                (Some(_), _) => &["archive-names"],
                (None, true) => &["accent"],
                (None, false) => &["dim-label"],
            });
        let paler = self.quiet.as_deref().map(paler);
        widgets.tile.subtitle.set_attributes(paler.as_ref());
        let is_dot = self.unread_count == 0 && self.is_marked_unread;
        widgets.badge.set_label(&if is_dot {
            String::new()
        } else {
            self.unread_count.to_string()
        });
        let mut badge_classes = vec!["unread-badge"];
        badge_classes.extend(self.is_muted.then_some("muted"));
        badge_classes.extend(is_dot.then_some("dot"));
        widgets.badge.put_css_classes(&badge_classes);
        widgets.badge.set_visible(self.has_unread());
        widgets.menu.replace(match &self.menu {
            Some(entries) => RowMenu::Other(entries.clone()),
            None => RowMenu::Chat(
                self.id,
                RowState {
                    is_pinned: self.is_pinned,
                    is_muted: self.is_muted,
                    has_unread: self.has_unread(),
                    is_archived: self.is_archived,
                    is_in_folder: self.is_in_folder,
                },
                self.removal.clone(),
            ),
        });
    }
}

impl ChatRow {
    fn bind_tags(&self, widgets: &mut ChatRowWidgets) {
        let has_tags = !self.tags.is_empty();
        widgets.tile.set_one_line(has_tags);
        if has_tags {
            let line = widgets.tags.get_or_insert_with(|| {
                let line = FolderTags::default();
                line.set_margin_top(4);
                widgets.tile.add_below_subtitle(&line);
                line
            });
            line.set(&self.tags);
        }
        if let Some(line) = &widgets.tags {
            line.set_visible(has_tags);
        }
    }

    fn bind_topic(&self, widgets: &mut ChatRowWidgets) {
        let Some(topic) = &self.topic else { return };
        widgets
            .topic
            .get_or_insert_with(|| {
                let icon = TopicIcon::new(TOPIC_ICON_SIZE);
                widgets.tile.replace_avatar(&icon.root);
                icon
            })
            .set(&topic.mark);
        widgets.lock.set_visible(topic.is_closed);
    }
}
