use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{gdk, gio};
use relm4::typed_view::list::RelmListItem;
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::types::Chat;

use crate::components::badge::Badge;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::custom_emoji;
use crate::components::receipt;
use crate::components::topic_icon::{TopicIcon, TopicMark};
use crate::components::widgets::{MenuEntry, add_context_menu_with, fill_menu};
use crate::features::chat_removal;
use crate::features::media;
use crate::features::mute;
use crate::features::sidebar::row_actions::{RowState, fill_row_menu};
use crate::libs::format::format_date;
use crate::modules::communities;
use crate::modules::message_body::{self, Receipt};
use crate::modules::store::{self, Store};

const THUMBNAIL_SIZE: i32 = 36;
const TOPIC_ICON_SIZE: i32 = 36;

pub(in crate::features::sidebar) struct ChatRow {
    pub(in crate::features::sidebar) id: i64,
    pub(in crate::features::sidebar) order: i64,
    pub(in crate::features::sidebar) tile: ChatTileData,
    /// "You" or a group member's first name, or "Draft", highlighted on a line above the preview.
    pub(in crate::features::sidebar) preview_author: Option<String>,
    /// Minithumbnail of the last message's picture, shown before the preview text.
    pub(in crate::features::sidebar) thumbnail: Option<Vec<u8>>,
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
    /// Marked as unread by hand: a dot instead of a count.
    pub(in crate::features::sidebar) is_marked_unread: bool,
    /// The last items of its menu.
    pub(in crate::features::sidebar) removal: Vec<MenuEntry>,
    pub(in crate::features::sidebar) has_mention: bool,
    pub(in crate::features::sidebar) has_reaction: bool,
    /// Set when the row is a topic of a group instead of a chat.
    pub(in crate::features::sidebar) topic: Option<TopicPart>,
    /// The row stands for all chats of a community.
    is_community: bool,
    /// Set when the menu isn't that of a chat.
    pub(in crate::features::sidebar) menu: Option<Vec<MenuEntry>>,
}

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
        let draft = store::draft_text(chat).filter(|_| activity.is_none());
        let (preview_author, preview, receipt, date) = match draft {
            Some((text, date)) => (
                Some(gettext("Draft")),
                Some(message_body::two_line_snippet(text)),
                Receipt::None,
                format_date(date),
            ),
            None => (
                last_message.and_then(|m| store.preview_author(chat, m)),
                last_message.map(|m| message_body::two_line_snippet(&media::preview_text(m))),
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
        let thumbnail = last_message
            .filter(|_| draft.is_none() && !is_typing)
            .and_then(|m| media::preview_thumbnail(&m.content));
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
            thumbnail,
            receipt,
            date,
            unread_count: chat.unread_count,
            is_muted: store.is_muted(chat),
            is_pinned,
            is_archived: store::list_order(chat, &TdChatList::Archive) != 0,
            is_marked_unread: chat.is_marked_as_unread,
            removal: chat_removal::menu_entries(store, chat),
            topic: None,
            is_community: false,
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
            menu: Some(community_menu(id, store.communities.is_muted(id))),
            ..row
        })
    }

    pub(in crate::features::sidebar) fn has_unread(&self) -> bool {
        self.unread_count > 0 || self.is_marked_unread
    }
}

fn community_menu(id: i64, is_muted: bool) -> Vec<MenuEntry> {
    let entry = |label, action| MenuEntry {
        label,
        action,
        target: Some(id),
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
    lock: gtk::Image,
    mute: gtk::Image,
    receipt: gtk::Image,
    date: gtk::Label,
    preview_author: gtk::Label,
    thumbnail: gtk::Picture,
    /// Its size, whatever the picture's own is.
    thumbnail_place: gtk::Overlay,
    thumbnail_generation: Rc<Cell<u64>>,
    badge: Badge,
    mention: Badge,
    reaction: gtk::Image,
    menu: gio::Menu,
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
        let sent = gtk::Box::builder().spacing(3).build();
        sent.append(&receipt);
        sent.append(&date);
        tile.add_title_end(&sent);

        let preview_author = gtk::Label::builder()
            .css_classes(["accent"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let thumbnail = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .css_classes(["preview-thumbnail"])
            .build();
        thumbnail.set_overflow(gtk::Overflow::Hidden);
        let place = gtk::Box::builder()
            .width_request(THUMBNAIL_SIZE)
            .height_request(THUMBNAIL_SIZE)
            .build();
        let thumbnail_place = gtk::Overlay::builder()
            .child(&place)
            .valign(gtk::Align::Start)
            .margin_top(2)
            .margin_end(4)
            .visible(false)
            .build();
        thumbnail_place.add_overlay(&thumbnail);
        tile.add_subtitle_start(&thumbnail_place);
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

        let menu = gio::Menu::new();
        let _ = add_context_menu_with(
            &tile.root,
            &menu,
            |_, _| {},
            |menu| {
                let row = menu.popover.parent();
                let chat_id = row.and_then(|row| row.widget_name().parse().ok());
                mute::attach_to(menu, "chat.mute", chat_id);
                mute::attach_to(menu, "topic.mute", None);
            },
        );

        (
            tile.root.clone(),
            ChatRowWidgets {
                tile,
                topic: None,
                lock,
                mute,
                receipt,
                date,
                preview_author,
                thumbnail,
                thumbnail_place,
                thumbnail_generation: Rc::default(),
                badge,
                mention,
                reaction,
                menu,
            },
        )
    }

    fn bind(&mut self, widgets: &mut ChatRowWidgets, root: &mut gtk::Box) {
        // Files dropped on the list find their chat by it.
        root.set_widget_name(&self.id.to_string());
        widgets.tile.bind(&self.tile);
        self.bind_topic(widgets);
        if self.is_community {
            widgets.tile.avatar.add_css_class("community-avatar");
        } else {
            widgets.tile.avatar.remove_css_class("community-avatar");
        }
        widgets.mention.set_visible(self.has_mention);
        widgets.mention.set_css_classes(if self.is_muted {
            &["unread-badge", "mention", "muted"]
        } else {
            &["unread-badge", "mention"]
        });
        widgets.reaction.set_visible(self.has_reaction);
        widgets.reaction.set_css_classes(if self.is_muted {
            &["unread-badge", "reaction", "muted"]
        } else {
            &["unread-badge", "reaction"]
        });
        widgets.mute.set_visible(self.is_muted);
        receipt::show(&widgets.receipt, self.receipt);
        widgets.date.set_label(&self.date);
        let author = self.preview_author.as_deref().filter(|_| !self.is_typing);
        widgets.preview_author.set_label(author.unwrap_or_default());
        widgets.preview_author.set_visible(author.is_some());
        widgets
            .tile
            .subtitle
            .set_lines(if author.is_some() { 1 } else { 2 });
        widgets.preview_author.set_css_classes(if self.is_draft {
            &["draft"]
        } else {
            &["accent"]
        });
        bind_thumbnail(widgets, self.thumbnail.as_deref());
        widgets.tile.subtitle.set_css_classes(if self.is_typing {
            &["accent"]
        } else {
            &["dim-label"]
        });
        let is_dot = self.unread_count == 0 && self.is_marked_unread;
        widgets.badge.set_label(&if is_dot {
            String::new()
        } else {
            self.unread_count.to_string()
        });
        let mut badge_classes = vec!["unread-badge"];
        badge_classes.extend(self.is_muted.then_some("muted"));
        badge_classes.extend(is_dot.then_some("dot"));
        widgets.badge.set_css_classes(&badge_classes);
        widgets.badge.set_visible(self.has_unread());
        if let Some(entries) = &self.menu {
            fill_menu(&widgets.menu, entries);
            return;
        }
        fill_row_menu(
            &widgets.menu,
            self.id,
            RowState {
                is_pinned: self.is_pinned,
                is_muted: self.is_muted,
                has_unread: self.has_unread(),
                is_archived: self.is_archived,
            },
            &self.removal,
        );
    }
}

impl ChatRow {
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

fn bind_thumbnail(widgets: &ChatRowWidgets, bytes: Option<&[u8]>) {
    let generation = widgets.thumbnail_generation.get() + 1;
    widgets.thumbnail_generation.set(generation);
    let picture = &widgets.thumbnail;
    picture.set_paintable(gdk::Paintable::NONE);
    widgets.thumbnail_place.set_visible(bytes.is_some());
    let Some(bytes) = bytes else { return };

    let show = {
        let picture = picture.clone();
        let bytes = bytes.to_vec();
        let current = widgets.thumbnail_generation.clone();
        move || {
            if current.get() == generation {
                picture.set_paintable(
                    media::mini_texture(&bytes, (THUMBNAIL_SIZE, THUMBNAIL_SIZE), || {}).as_ref(),
                );
            }
        }
    };
    if let Some(texture) = media::mini_texture(bytes, (THUMBNAIL_SIZE, THUMBNAIL_SIZE), show) {
        picture.set_paintable(Some(&texture));
    }
}
