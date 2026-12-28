use gettextrs::gettext;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::UserStatus;
use tdlib_rs::types::{Chat, File, User};

use crate::components::avatar;
use crate::components::custom_emoji::{CustomEmoji, EmojiLabel, PREVIEW_SIDE, Places};
use crate::components::new_row::part;
use crate::features::media::animation::set_resting;
use crate::modules::identity::{Identity, Special};
use crate::modules::store::{Store, identity_of_user, user_name, user_status};

const BADGE_EMOJI: i32 = 18;

#[derive(Clone, Copy)]
pub struct TileLayout {
    pub avatar_size: i32,
    pub row_spacing: i32,
    pub has_subtitle: bool,
    pub is_heading: bool,
    pub has_online_dot: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct ChatTileData {
    pub title: String,
    pub subtitle: String,
    /// The custom emoji in the subtitle.
    pub places: Places,
    pub photo: Option<File>,
    pub special: Option<Special>,
    pub identity: Option<Identity>,
    pub is_online: bool,
}

impl ChatTileData {
    /// The subtitle is left empty for the caller.
    pub fn from_chat(store: &Store, chat: &Chat, in_list: bool) -> Self {
        Self {
            title: store.display_title(chat),
            subtitle: String::new(),
            places: Places::default(),
            photo: crate::modules::store::chat_photo(chat).cloned(),
            special: store.special(chat),
            identity: store.identity(chat, in_list),
            is_online: store.is_online(chat),
        }
    }

    pub fn from_user(user: &User) -> Self {
        Self {
            title: user_name(user),
            subtitle: user_status(user),
            places: Places::default(),
            photo: user.profile_photo.as_ref().map(|photo| photo.small.clone()),
            special: None,
            identity: identity_of_user(user),
            is_online: matches!(user.status, UserStatus::Online(_)),
        }
    }
}

pub struct ChatTile {
    pub root: gtk::Box,
    avatar_place: gtk::Overlay,
    pub avatar: adw::Avatar,
    avatar_file: Rc<Cell<i32>>,
    online: gtk::Box,
    title: gtk::Label,
    identity: IdentityBadge,
    title_row: gtk::Box,
    pub subtitle: gtk::Label,
    subtitle_emoji: EmojiLabel,
    /// The subtitle, and what is above it.
    subtitle_lines: gtk::Box,
    subtitle_column: gtk::Box,
    subtitle_row: gtk::Box,
    has_online_dot: bool,
}

impl ChatTile {
    pub fn new(layout: TileLayout) -> Self {
        let identity = IdentityBadge::new();
        let avatar = adw::Avatar::builder()
            .size(layout.avatar_size)
            .show_initials(true)
            .build();
        let online = part()
            .css_classes(["online-dot"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .build();
        let overlay = gtk::Overlay::builder().child(&avatar).build();
        if layout.has_online_dot {
            overlay.add_overlay(&online);
        }

        let title = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        title.set_css_classes(if layout.is_heading { &["heading"] } else { &[] });
        let title_row = part().spacing(8).build();
        title_row.append(&title);
        title_row.append(&identity.root);

        let subtitle = gtk::Label::builder()
            .css_classes(["dim-label"])
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        let subtitle_lines = part().orientation(gtk::Orientation::Vertical).build();
        let subtitle_emoji = EmojiLabel::new(&subtitle, PREVIEW_SIDE);
        set_resting(&subtitle_emoji.root, true);
        subtitle_lines.append(&subtitle_emoji.root);
        let subtitle_column = part().orientation(gtk::Orientation::Vertical).build();
        subtitle_column.append(&subtitle_lines);
        let subtitle_row = part().spacing(4).build();
        subtitle_row.append(&subtitle_column);

        let column = part()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .spacing(layout.row_spacing)
            .hexpand(true)
            .build();
        column.append(&title_row);
        if layout.has_subtitle {
            column.append(&subtitle_row);
        }

        let root = part().spacing(12).build();
        root.append(&overlay);
        root.append(&column);

        Self {
            root,
            avatar_place: overlay,
            avatar,
            avatar_file: Rc::default(),
            online,
            title,
            identity,
            title_row,
            subtitle,
            subtitle_emoji,
            subtitle_lines,
            subtitle_column,
            subtitle_row,
            has_online_dot: layout.has_online_dot,
        }
    }

    /// Something else stands where the avatar was.
    pub fn replace_avatar(&self, widget: &impl IsA<gtk::Widget>) {
        self.avatar_place.set_visible(false);
        self.root.prepend(widget);
    }

    pub fn add_after_title(&self, widget: &impl IsA<gtk::Widget>) {
        self.title_row.append(widget);
    }

    pub fn add_title_end(&self, widget: &impl IsA<gtk::Widget>) {
        widget.set_hexpand(true);
        widget.set_halign(gtk::Align::End);
        self.title_row.append(widget);
    }

    /// Beside both lines of the subtitle.
    pub fn add_subtitle_start(&self, widget: &impl IsA<gtk::Widget>) {
        self.subtitle_row.prepend(widget);
    }

    pub fn add_above_subtitle(&self, widget: &impl IsA<gtk::Widget>) {
        self.subtitle_lines.prepend(widget);
    }

    pub fn add_below_subtitle(&self, widget: &impl IsA<gtk::Widget>) {
        self.subtitle_column.append(widget);
    }

    /// What is above the subtitle moves in front of it, for the room of a line below.
    pub fn set_one_line(&self, is_one_line: bool) {
        let (orientation, spacing) = if is_one_line {
            (gtk::Orientation::Horizontal, 4)
        } else {
            (gtk::Orientation::Vertical, 0)
        };
        self.subtitle_lines.set_orientation(orientation);
        self.subtitle_lines.set_spacing(spacing);
    }

    /// Marks parts of the subtitle, in bytes.
    pub fn set_found(&self, places: Vec<Range<usize>>) {
        self.subtitle_emoji.set_found(places);
    }

    /// Room for two lines under the title, taken up even by shorter subtitles so that all
    /// rows are equally tall.
    pub fn reserve_two_lines(&self) {
        self.subtitle_row.add_css_class("two-lines");
        self.subtitle.set_single_line_mode(false);
        self.subtitle.set_wrap(true);
        self.subtitle.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        self.subtitle
            .set_natural_wrap_mode(gtk::NaturalWrapMode::None);
        self.subtitle.set_yalign(0.0);
    }

    pub fn add_subtitle_end(&self, widget: &impl IsA<gtk::Widget>) {
        self.subtitle_row.append(widget);
    }

    /// Only `set_*` calls: this runs for every row that scrolls into view.
    pub fn bind(&self, data: &ChatTileData) {
        bind_avatar(
            &self.avatar,
            &self.avatar_file,
            &data.title,
            data.photo.as_ref(),
            data.special,
        );
        if self.has_online_dot {
            self.online.set_visible(data.is_online);
        }
        self.title.set_label(&data.title);
        self.identity.set(data.identity);
        self.subtitle.set_label(&data.subtitle);
        self.subtitle_emoji.bind(data.places.clone());
    }
}

/// Static placeholders for a list that is still loading.
pub fn skeleton_rows() -> gtk::Box {
    const ROWS: usize = 6;
    let column = part()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Start)
        .can_target(false)
        .build();
    for _ in 0..ROWS {
        let row = part().css_classes(["skeleton-row"]).spacing(12).build();
        let lines = part()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .spacing(8)
            .build();
        for width in [150, 210] {
            let bar = part()
                .css_classes(["skeleton-bar"])
                .halign(gtk::Align::Start)
                .build();
            bar.set_size_request(width, 12);
            lines.append(&bar);
        }
        let circle = part().css_classes(["skeleton-circle"]).build();
        circle.set_size_request(48, 48);
        row.append(&circle);
        row.append(&lines);
        column.append(&row);
    }
    column
}

pub fn bind_avatar(
    avatar: &adw::Avatar,
    bound_file: &Rc<Cell<i32>>,
    title: &str,
    photo: Option<&File>,
    special: Option<Special>,
) {
    avatar.set_text(Some(&avatar_text(title)));
    avatar.set_show_initials(special.is_none());
    avatar.set_icon_name(special.map(Special::icon));
    avatar::bind(avatar, bound_file, photo.filter(|_| special.is_none()));
}

/// libadwaita takes initials from the first letter of each word, so a title without letters
/// ("2402") would show an empty circle. Its first two characters, one per word, stand in.
pub fn avatar_text(title: &str) -> String {
    if title.chars().any(char::is_alphabetic) {
        return title.to_owned();
    }
    let mut digits = title.chars().filter(|c| !c.is_whitespace());
    match (digits.next(), digits.next()) {
        (Some(first), Some(second)) => format!("{first} {second}"),
        (Some(only), None) => only.to_string(),
        (None, _) => String::new(),
    }
}

/// Follows a name: a status emoji, a star or check mark, or a warning.
pub struct IdentityBadge {
    pub root: gtk::Box,
    emoji: CustomEmoji,
    icon: gtk::Image,
    chip: gtk::Label,
}

impl IdentityBadge {
    pub fn new() -> Self {
        let icon = gtk::Image::builder().pixel_size(16).visible(false).build();
        icon.add_css_class("identity-badge");
        let chip = gtk::Label::builder().visible(false).build();
        chip.add_css_class("identity-chip");
        let root = part().valign(gtk::Align::Center).visible(false).build();
        // A list of moving badges would never let the screen rest.
        set_resting(&root, true);
        let emoji = CustomEmoji::new(BADGE_EMOJI);
        emoji.root().set_visible(false);
        emoji.root().add_css_class("identity-badge");
        root.append(emoji.root());
        root.append(&icon);
        root.append(&chip);

        IdentityBadge {
            root,
            emoji,
            icon,
            chip,
        }
    }

    pub fn set(&self, identity: Option<Identity>) {
        let (icon, word) = match identity {
            Some(Identity::Verified) => (Some("ggram-verified-symbolic"), None),
            Some(Identity::Emoji { is_verified, .. }) => {
                (is_verified.then_some("ggram-verified-symbolic"), None)
            }
            Some(Identity::Premium) => (Some("ggram-star-symbolic"), None),
            Some(Identity::Scam) => (None, Some(gettext("SCAM"))),
            Some(Identity::Fake) => (None, Some(gettext("FAKE"))),
            None => (None, None),
        };

        let emoji_id = identity.and_then(Identity::emoji_id);
        match emoji_id {
            Some(id) => self.emoji.show(id),
            None => self.emoji.clear(),
        }
        self.emoji.root().set_visible(emoji_id.is_some());
        self.icon.set_icon_name(icon);
        self.icon.set_visible(icon.is_some());
        self.chip.set_label(word.as_deref().unwrap_or_default());
        self.chip.set_visible(word.is_some());
        self.root.set_visible(identity.is_some());
    }
}
