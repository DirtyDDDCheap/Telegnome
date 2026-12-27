//! The preview of the link in a message: the site, a title, some text and a picture.

use std::cell::OnceCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::{LinkPreviewAlbumMedia, LinkPreviewType, MessageContent};
use tdlib_rs::types::{File, FormattedText, LinkPreview, Photo, PhotoSize};

use super::custom_emoji::{self, EmojiLabel};
use super::message_bubble::bubble_media::MediaContent;
use super::message_bubble::stats::Stamp;
use super::thumbnail::Thumbnail;
use crate::features::media::{self, Media, MediaKind};
use crate::modules::{markup, rich_text};

/// The side of a small picture beside the text.
const SIDE: i32 = 56;
const MAX_WIDTH_CHARS: i32 = 46;
const MIN_WIDTH_CHARS: i32 = 10;
const TITLE_LINES: i32 = 3;
/// As in Telegram for macOS.
const TEXT_LINES: usize = 10;

/// What a row keeps of a link's preview.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkCard {
    pub url: String,
    site: String,
    title: String,
    text: FormattedText,
    /// A small picture beside the text.
    image: Option<File>,
    /// A picture, a video or a file as wide as the preview.
    pub media: Option<Media>,
    /// The link is about the media, which opens here; otherwise it illustrates the page.
    pub is_media_shown: bool,
    is_media_first: bool,
    pub is_over_text: bool,
    has_instant_view: bool,
    pub skips_question: bool,
    /// The picture can be large or small, as the sender wants.
    pub can_resize: bool,
    pub is_large: bool,
}

impl LinkCard {
    pub fn of(content: &MessageContent) -> Option<Self> {
        match content {
            MessageContent::MessageText(text) => text.link_preview.as_ref().map(Self::new),
            _ => None,
        }
    }

    pub fn new(preview: &LinkPreview) -> Self {
        let shown = shown_media(&preview.r#type);
        let is_media_shown = shown.is_some();
        let picture = picture(&preview.r#type);
        let is_large = preview.show_large_media || !preview.has_large_media;
        let illustration = || match picture {
            Some(Picture::Photo(photo)) if preview.show_large_media => media::photo_media(photo),
            Some(Picture::Player(photo, duration)) if is_large => Some(Media {
                kind: MediaKind::Embed,
                duration,
                ..media::photo_media(photo)?
            }),
            _ => None,
        };
        let media = shown.or_else(illustration);
        let image = picture
            .filter(|_| media.is_none())
            .and_then(|picture| small(picture.sizes()));
        let title = if preview.title.is_empty() {
            &preview.author
        } else {
            &preview.title
        };
        Self {
            url: preview.url.clone(),
            site: if preview.site_name.is_empty() {
                preview.display_url.clone()
            } else {
                preview.site_name.clone()
            },
            title: title.clone(),
            text: rich_text::first_lines(
                &preview.description,
                TEXT_LINES,
                MAX_WIDTH_CHARS as usize,
            ),
            image,
            media,
            is_media_shown,
            is_media_first: preview.show_media_above_description,
            is_over_text: preview.show_above_text,
            has_instant_view: preview.instant_view_version > 0,
            skips_question: preview.skip_confirmation,
            can_resize: preview.has_large_media,
            is_large: preview.show_large_media,
        }
    }

    pub fn site(&self) -> &str {
        &self.site
    }

    /// One line about the page.
    pub fn summary(&self) -> &str {
        [&self.title, &self.text.text, &self.url]
            .into_iter()
            .find(|text| !text.is_empty())
            .map_or("", String::as_str)
    }

    pub fn thumbnail(&self) -> Option<File> {
        let media = self.media.clone().and_then(Media::into_preview);
        self.image.clone().or(media.map(|preview| preview.file))
    }
}

/// The photo, video or file that the link leads to.
fn shown_media(kind: &LinkPreviewType) -> Option<Media> {
    use LinkPreviewType as Kind;
    Some(match kind {
        Kind::Photo(link) => media::photo_media(&link.photo)?,
        Kind::Video(link) => media::video_media(&link.video),
        Kind::Animation(link) => media::animation_media(&link.animation),
        Kind::VideoNote(link) => media::video_note_media(&link.video_note),
        Kind::VoiceNote(link) => media::voice_media(&link.voice_note),
        Kind::Audio(link) => media::audio_media(&link.audio),
        Kind::Document(link) => media::document_media(&link.document),
        Kind::Album(link) => match link.media.first()? {
            LinkPreviewAlbumMedia::Photo(first) => media::photo_media(&first.photo)?,
            LinkPreviewAlbumMedia::Video(first) => media::video_media(&first.video),
        },
        _ => return None,
    })
}

/// What illustrates a page.
#[derive(Clone, Copy)]
enum Picture<'a> {
    Photo(&'a Photo),
    /// Of a video or a song that plays on its site, with its duration.
    Player(&'a Photo, i32),
    Avatar(&'a [PhotoSize]),
}

impl<'a> Picture<'a> {
    fn sizes(self) -> &'a [PhotoSize] {
        match self {
            Self::Photo(photo) | Self::Player(photo, _) => &photo.sizes,
            Self::Avatar(sizes) => sizes,
        }
    }
}

fn picture(kind: &LinkPreviewType) -> Option<Picture<'_>> {
    use LinkPreviewType as Kind;
    match kind {
        Kind::Article(link) => link.photo.as_ref().map(Picture::Photo),
        Kind::App(link) => link.photo.as_ref().map(Picture::Photo),
        Kind::WebApp(link) => link.photo.as_ref().map(Picture::Photo),
        Kind::EmbeddedVideoPlayer(link) => {
            let photo = link.thumbnail.as_ref();
            photo.map(|photo| Picture::Player(photo, link.duration))
        }
        Kind::EmbeddedAnimationPlayer(link) => {
            let photo = link.thumbnail.as_ref();
            photo.map(|photo| Picture::Player(photo, link.duration))
        }
        Kind::EmbeddedAudioPlayer(link) => {
            let photo = link.thumbnail.as_ref();
            photo.map(|photo| Picture::Player(photo, link.duration))
        }
        Kind::Chat(link) => link.photo.as_ref().map(|p| Picture::Avatar(&p.sizes)),
        Kind::User(link) => link.photo.as_ref().map(|p| Picture::Avatar(&p.sizes)),
        Kind::VideoChat(link) => link.photo.as_ref().map(|p| Picture::Avatar(&p.sizes)),
        Kind::ChannelBoost(link) => link.photo.as_ref().map(|p| Picture::Avatar(&p.sizes)),
        Kind::SupergroupBoost(link) => link.photo.as_ref().map(|p| Picture::Avatar(&p.sizes)),
        _ => None,
    }
}

fn small(sizes: &[PhotoSize]) -> Option<File> {
    media::photo_size_for(sizes, SIDE).map(|size| size.photo.clone())
}

/// The preview in a message's row. Its widgets are made for the first link that the row shows:
/// most rows never have one.
#[derive(Clone)]
pub struct LinkCardView {
    pub root: gtk::Box,
    content: Rc<OnceCell<Content>>,
}

struct Content {
    /// Keeps the texts from being wider than a picture below them.
    head: adw::Clamp,
    /// The texts and the small picture in it.
    texts: gtk::Box,
    site: gtk::Label,
    title: gtk::Label,
    text: gtk::Label,
    emoji: EmojiLabel,
    thumbnail: Thumbnail,
    media: MediaContent,
    instant_view: gtk::Button,
}

impl LinkCardView {
    pub fn new() -> Self {
        Self {
            root: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(6)
                .css_classes(["link-card"])
                .visible(false)
                .build(),
            content: Rc::default(),
        }
    }

    pub fn bind(&self, message_id: i64, card: Option<&LinkCard>) {
        self.root.set_visible(card.is_some());
        let Some(card) = card else {
            return self.unbind();
        };

        let content = self.content.get_or_init(|| Content::new(&self.root));
        content.site.set_label(&card.site);
        content.site.set_visible(!card.site.is_empty());
        content.title.set_label(&card.title);
        content.title.set_visible(!card.title.is_empty());
        content.text.set_markup(&markup::formatted(&card.text));
        content.emoji.bind(custom_emoji::places_in(&card.text));
        let has_text = !card.text.text.is_empty();
        content.emoji.root.set_visible(has_text);
        content.thumbnail.show(card.image.as_ref());
        content
            .media
            .bind(message_id, card.media.as_ref(), false, &Stamp::default());
        let framed = card.media.as_ref().filter(|media| {
            matches!(
                media.kind,
                MediaKind::Photo | MediaKind::Video | MediaKind::Animation | MediaKind::Embed
            )
        });
        let is_list = super::message_bubble::is_list_mode();
        let width = match framed {
            Some(media) => media::captioned_width(media.size.0),
            // It gets no more than that, but would be measured with all the width there is: its
            // lines would be longer and its height too small.
            None if is_list => content.texts.measure(gtk::Orientation::Horizontal, -1).1,
            None => i32::MAX,
        };
        content.head.set_maximum_size(width);
        content.head.set_tightening_threshold(width);
        content.head.set_halign(if framed.is_none() && is_list {
            gtk::Align::Start
        } else {
            gtk::Align::Fill
        });
        // Else the box would go on beside the picture, below a longer message.
        self.root.set_halign(if framed.is_some() || is_list {
            gtk::Align::Start
        } else {
            gtk::Align::Fill
        });
        let picture = &content.media.picture_box;
        if card.is_media_first {
            self.root.reorder_child_after(picture, None::<&gtk::Widget>);
        } else {
            self.root.reorder_child_after(picture, Some(&content.head));
        }
        content.instant_view.set_visible(card.has_instant_view);
        let target = message_id.to_variant();
        content.instant_view.set_action_target_value(Some(&target));
        content
            .instant_view
            .set_action_name(Some("msg.instant-view"));
    }

    pub fn unbind(&self) {
        if let Some(content) = self.content.get() {
            content.media.unbind();
        }
    }
}

impl Content {
    fn new(root: &gtk::Box) -> Self {
        let site = line("link-card-site", 1);
        let title = line("link-card-title", TITLE_LINES);
        let text = line("link-card-text", -1);
        text.set_ellipsize(gtk::pango::EllipsizeMode::None);
        text.connect_activate_link(|label, uri| {
            let _ = label.activate_action("msg.link", Some(&uri.to_variant()));
            glib::Propagation::Stop
        });
        let emoji = EmojiLabel::new(&text, custom_emoji::SIDE);
        emoji.uncover_on_click(|| true);
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();
        texts.append(&site);
        texts.append(&title);
        texts.append(&emoji.root);

        let thumbnail = Thumbnail::sized(SIDE);
        thumbnail.root.set_valign(gtk::Align::Start);
        thumbnail.root.set_margin_top(2);
        let head = gtk::Box::builder().spacing(10).build();
        head.append(&texts);
        head.append(&thumbnail.root);
        head.set_cursor_from_name(Some("pointer"));

        let media = MediaContent::new();
        media.picture_box.set_halign(gtk::Align::Start);
        // Not measured by its height, see the message's row.
        media.picture_box.set_valign(gtk::Align::Start);
        let shown_id = media.message_id.clone();
        let click = gtk::GestureClick::new();
        click.connect_released(move |gesture, _, _, _| {
            if let Some(widget) = gesture.widget() {
                let target = shown_id.get().to_variant();
                let _ = widget.activate_action("msg.open-preview", Some(&target));
            }
        });
        head.add_controller(click);
        let (texts, head) = (head.clone(), adw::Clamp::builder().child(&head).build());

        let label = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        label.append(&gtk::Image::from_icon_name("ggram-instant-view-symbolic"));
        label.append(&gtk::Label::new(Some(&gettext("Instant View"))));
        let instant_view = gtk::Button::builder()
            .child(&label)
            .css_classes(["flat", "link-card-button"])
            .build();

        root.append(&head);
        root.append(&media.picture_box);
        root.append(&media.card);
        root.append(&instant_view);
        Self {
            head,
            texts,
            site,
            title,
            text,
            emoji,
            thumbnail,
            media,
            instant_view,
        }
    }
}

fn line(class: &str, lines: i32) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .lines(lines)
        .width_chars(MIN_WIDTH_CHARS)
        .max_width_chars(MAX_WIDTH_CHARS)
        .build()
}
