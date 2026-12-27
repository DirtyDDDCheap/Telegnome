use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{gdk, gio};
use relm4::typed_view::list::RelmListItem;

use crate::components::badge::Badge;
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout};
use crate::components::widgets::MenuEntry;
use crate::components::widgets::add_context_menu;
use crate::features::media;
use crate::features::sidebar::row_actions::{RowState, fill_row_menu};

const THUMBNAIL_SIZE: i32 = 36;

pub(super) struct ChatRow {
    pub(super) id: i64,
    pub(super) order: i64,
    pub(super) tile: ChatTileData,
    /// "You" or a group member's first name, or "Draft", highlighted on a line above the preview.
    pub(super) preview_author: Option<String>,
    /// Minithumbnail of the last message's picture, shown before the preview text.
    pub(super) thumbnail: Option<Vec<u8>>,
    pub(super) is_typing: bool,
    pub(super) is_draft: bool,
    /// Delivery mark and time of the last message: "✓✓ 14:05".
    pub(super) date: String,
    pub(super) unread_count: i32,
    /// Muted chats get a grey unread badge.
    pub(super) is_muted: bool,
    pub(super) is_pinned: bool,
    pub(super) is_archived: bool,
    /// Marked as unread by hand: a dot instead of a count.
    pub(super) is_marked_unread: bool,
    /// The last items of its menu.
    pub(super) removal: Vec<MenuEntry>,
    pub(super) has_mention: bool,
    pub(super) has_reaction: bool,
}

impl ChatRow {
    pub(super) fn has_unread(&self) -> bool {
        self.unread_count > 0 || self.is_marked_unread
    }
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
    mute: gtk::Image,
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
        tile.add_after_title(&mute);
        let date = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        tile.add_title_end(&date);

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
        add_context_menu(&tile.root, &menu);

        (
            tile.root.clone(),
            ChatRowWidgets {
                tile,
                mute,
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
        widgets
            .date
            .set_markup(&crate::modules::message_body::receipt_markup(&self.date));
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
