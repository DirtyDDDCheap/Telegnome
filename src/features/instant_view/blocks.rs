//! The widgets of a page: one for each of its blocks.

use std::collections::HashMap;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{glib, pango};
use relm4::{adw, gtk};
use tdlib_rs::enums::{PageBlock, PageBlockHorizontalAlignment, RichText};
use tdlib_rs::types::{
    PageBlockCaption, PageBlockRelatedArticle, PageBlockTable, PageBlockTableCell, Photo,
};

use super::text::{PAGE_SCHEME, Text};
use crate::components::message_bubble::bubble_media::MediaContent;
use crate::components::thumbnail::Thumbnail;
use crate::features::media::{self, Media, MediaKind};
use crate::libs::format::format_day;

/// Pictures are decoded for the page's full width on a screen with twice the pixels.
const PICTURE_WIDTH: i32 = 1280;
const ARTICLE_PICTURE: i32 = 64;
const CELL_WIDTH_CHARS: i32 = 32;
/// Tables with more columns scroll sideways.
const MAX_COLUMNS: usize = 4;
const MAP_ZOOM: i32 = 15;

/// A photo, video or file in the page. A click on one with a `link` opens that.
pub struct PageMedia {
    pub media: Media,
    pub link: Option<String>,
    pub view: MediaContent,
}

/// What a page's links and media refer to.
#[derive(Default)]
pub struct Shown {
    pub anchors: HashMap<String, gtk::Widget>,
    pub media: Vec<PageMedia>,
}

pub struct Builder {
    pub shown: Shown,
    /// A click on a link.
    pub open: Rc<dyn Fn(&str)>,
}

impl Builder {
    pub fn fill(&mut self, root: &gtk::Box, blocks: &[PageBlock]) {
        for block in blocks {
            let Some(widget) = self.block(block) else {
                continue;
            };
            if root.first_child().is_some() {
                widget.set_margin_top(gap_above(block));
            }
            root.append(&widget);
        }
    }

    fn block(&mut self, block: &PageBlock) -> Option<gtk::Widget> {
        use PageBlock as Block;
        match block {
            Block::Title(block) => self.label(&block.title, "page-title"),
            Block::Subtitle(block) => self.label(&block.subtitle, "page-subtitle"),
            Block::Header(block) => self.label(&block.header, "page-header"),
            Block::Subheader(block) => self.label(&block.subheader, "page-subheader"),
            Block::Kicker(block) => self.label(&block.kicker, "page-kicker"),
            Block::Paragraph(block) => self.label(&block.text, "page-text"),
            Block::Footer(block) => self.label(&block.footer, "page-caption"),
            Block::AuthorDate(block) => self.author_date(&block.author, block.publish_date),
            Block::Preformatted(block) => self.label(&block.text, "page-code"),
            Block::Divider => Some(
                gtk::Separator::builder()
                    .halign(gtk::Align::Center)
                    .width_request(120)
                    .build()
                    .upcast(),
            ),
            Block::Anchor(block) => {
                let place = gtk::Box::new(gtk::Orientation::Vertical, 0).upcast();
                self.add_anchor(&block.name, &place);
                Some(place)
            }
            Block::List(block) => {
                let list = column(8);
                let labels = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
                for item in &block.items {
                    let label = gtk::Label::builder()
                        .label(&item.label)
                        .css_classes(["page-text"])
                        .xalign(1.0)
                        .valign(gtk::Align::Start)
                        .build();
                    labels.add_widget(&label);
                    let content = column(0);
                    content.set_hexpand(true);
                    self.fill(&content, &item.page_blocks);
                    let row = gtk::Box::builder().spacing(10).build();
                    row.append(&label);
                    row.append(&content);
                    list.append(&row);
                }
                Some(list.upcast())
            }
            Block::BlockQuote(block) => {
                let quote = column(4);
                quote.add_css_class("page-quote");
                self.append(&quote, &block.text, "page-text");
                self.append(&quote, &block.credit, "page-caption");
                Some(quote.upcast())
            }
            Block::PullQuote(block) => {
                let quote = column(4);
                self.append(&quote, &block.text, "page-pull-quote");
                self.append(&quote, &block.credit, "page-caption");
                let mut child = quote.first_child();
                while let Some(widget) = child {
                    child = widget.next_sibling();
                    if let Ok(label) = widget.downcast::<gtk::Label>() {
                        label.set_xalign(0.5);
                        label.set_justify(gtk::Justification::Center);
                    }
                }
                Some(quote.upcast())
            }
            Block::Photo(block) => {
                let photo = self.photo(block.photo.as_ref()?, &block.url)?;
                Some(self.figure(&photo, &block.caption))
            }
            Block::Video(block) => {
                let media = media::video_media(block.video.as_ref()?);
                let (width, height) = block
                    .video
                    .as_ref()
                    .map(|video| (video.width, video.height))?;
                let video = self.media(sized(media, width, height), None);
                Some(self.figure(&video, &block.caption))
            }
            Block::Animation(block) => {
                let animation = block.animation.as_ref()?;
                let media = media::animation_media(animation);
                let media = sized(media, animation.width, animation.height);
                let animation = self.media(media, None);
                Some(self.figure(&animation, &block.caption))
            }
            Block::Audio(block) => {
                let audio = self.media(media::audio_media(block.audio.as_ref()?), None);
                Some(self.figure(&audio, &block.caption))
            }
            Block::VoiceNote(block) => {
                let voice = self.media(media::voice_media(block.voice_note.as_ref()?), None);
                Some(self.figure(&voice, &block.caption))
            }
            Block::Cover(block) => self.block(&block.cover),
            Block::Embedded(block) => {
                let embedded = match &block.poster_photo {
                    Some(photo) => {
                        let mut media = photo_media(photo)?;
                        media.kind = MediaKind::Embed;
                        self.media(media, Some(block.url.clone()))
                    }
                    None if block.url.is_empty() => return None,
                    None => self.link_row(&gettext("Open in Browser"), &block.url, &block.url),
                };
                Some(self.figure(&embedded, &block.caption))
            }
            Block::EmbeddedPost(block) => {
                let post = column(0);
                post.add_css_class("page-quote");
                let author = gtk::Label::builder()
                    .label(&block.author)
                    .css_classes(["heading"])
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                post.append(&author);
                if block.date > 0 {
                    let date = gtk::Label::builder()
                        .label(format_day(block.date))
                        .css_classes(["page-caption"])
                        .xalign(0.0)
                        .margin_bottom(8)
                        .build();
                    post.append(&date);
                }
                self.fill(&post, &block.page_blocks);
                Some(self.figure(&post.upcast(), &block.caption))
            }
            Block::Collage(block) => {
                let collage = self.collage(&block.page_blocks);
                Some(self.figure(&collage, &block.caption))
            }
            Block::Slideshow(block) => {
                let slides = self.slideshow(&block.page_blocks);
                Some(self.figure(&slides, &block.caption))
            }
            Block::ChatLink(block) => {
                let url = format!("https://t.me/{}", block.username);
                let name = format!("@{}", block.username);
                Some(self.link_row(&block.title, &name, &url))
            }
            Block::Table(block) => Some(self.table(block)),
            Block::Details(block) => {
                let content = column(0);
                content.set_margin_top(12);
                self.fill(&content, &block.page_blocks);
                let header = self.label(&block.header, "page-subheader");
                let details = gtk::Expander::builder()
                    .expanded(block.is_open)
                    .child(&content)
                    .css_classes(["page-details"])
                    .build();
                details.set_label_widget(header.as_ref());
                Some(details.upcast())
            }
            Block::RelatedArticles(block) => {
                let articles = column(4);
                if let Some(header) = self.label(&block.header, "page-subheader") {
                    header.set_margin_bottom(8);
                    articles.append(&header);
                }
                for article in &block.articles {
                    articles.append(&self.article(article));
                }
                Some(articles.upcast())
            }
            Block::Map(block) => {
                let place = &block.location;
                let (latitude, longitude) = (place.latitude, place.longitude);
                let url = format!(
                    "https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map={MAP_ZOOM}/{latitude}/{longitude}"
                );
                let position = format!("{latitude:.5}, {longitude:.5}");
                let map = self.link_row(&gettext("Location"), &position, &url);
                Some(self.figure(&map, &block.caption))
            }
        }
    }

    fn add_anchor(&mut self, name: &str, widget: &gtk::Widget) {
        self.shown.anchors.insert(name.to_owned(), widget.clone());
    }

    /// `None` for an empty text.
    fn label(&mut self, text: &RichText, class: &str) -> Option<gtk::Widget> {
        let text = Text::of(text);
        if text.is_empty() && text.anchors.is_empty() {
            return None;
        }
        Some(self.markup(&text, class).upcast())
    }

    fn markup(&mut self, text: &Text, class: &str) -> gtk::Label {
        let label = gtk::Label::builder()
            .css_classes([class])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .build();
        label.set_markup(text.markup.trim());
        let open = self.open.clone();
        label.connect_activate_link(move |_, uri| {
            open(uri);
            glib::Propagation::Stop
        });
        for name in &text.anchors {
            self.add_anchor(name, label.upcast_ref());
        }
        label
    }

    fn append(&mut self, root: &gtk::Box, text: &RichText, class: &str) {
        if let Some(label) = self.label(text, class) {
            root.append(&label);
        }
    }

    fn author_date(&mut self, author: &RichText, date: i32) -> Option<gtk::Widget> {
        let mut text = Text::of(author);
        let day = (date > 0).then(|| format_day(date));
        text.markup = match (text.is_empty(), day) {
            (true, None) => return None,
            (true, Some(day)) => day,
            (false, None) => gettext("By {author}").replace("{author}", &text.markup),
            (false, Some(day)) => gettext("By {author} • {date}")
                .replace("{date}", &day)
                .replace("{author}", &text.markup),
        };
        Some(self.markup(&text, "page-caption").upcast())
    }

    fn figure(&mut self, content: &gtk::Widget, caption: &PageBlockCaption) -> gtk::Widget {
        let figure = column(8);
        figure.append(content);
        self.append(&figure, &caption.text, "page-caption");
        self.append(&figure, &caption.credit, "page-credit");
        figure.upcast()
    }

    fn photo(&mut self, photo: &Photo, link: &str) -> Option<gtk::Widget> {
        let link = (!link.is_empty()).then(|| link.to_owned());
        Some(self.media(photo_media(photo)?, link))
    }

    fn media(&mut self, media: Media, link: Option<String>) -> gtk::Widget {
        let view = MediaContent::new();
        // The actions on it carry its number.
        let number = self.shown.media.len() as i64 + 1;
        view.bind(number, Some(&media), false, "");
        let widget: gtk::Widget = if media.kind.is_visual() {
            // As high as its width asks for, also in a narrow window.
            view.picture_box.set_size_request(-1, -1);
            view.picture_box.set_cursor_from_name(Some("pointer"));
            // Centers a small picture instead of stretching it.
            adw::Clamp::builder()
                .maximum_size(media.size.0)
                .tightening_threshold(media.size.0)
                .child(&view.picture_box)
                .build()
                .upcast()
        } else {
            view.card.clone().upcast()
        };
        self.shown.media.push(PageMedia { media, link, view });
        widget
    }

    fn collage(&mut self, blocks: &[PageBlock]) -> gtk::Widget {
        let collage = column(4);
        for pair in blocks.chunks(2) {
            let row = gtk::Box::builder().spacing(4).homogeneous(true).build();
            for block in pair {
                if let Some(widget) = self.block(block) {
                    row.append(&widget);
                }
            }
            collage.append(&row);
        }
        collage.upcast()
    }

    fn slideshow(&mut self, blocks: &[PageBlock]) -> gtk::Widget {
        let carousel = adw::Carousel::builder().spacing(12).build();
        for block in blocks {
            if let Some(widget) = self.block(block) {
                widget.set_valign(gtk::Align::Center);
                widget.set_hexpand(true);
                carousel.append(&widget);
            }
        }
        let dots = adw::CarouselIndicatorDots::new();
        dots.set_carousel(Some(&carousel));
        let slides = column(4);
        slides.append(&carousel);
        slides.append(&dots);
        slides.upcast()
    }

    fn link_row(&self, title: &str, detail: &str, url: &str) -> gtk::Widget {
        self.button_row(None, title, detail, url)
    }

    fn article(&mut self, article: &PageBlockRelatedArticle) -> gtk::Widget {
        let picture = article.photo.as_ref().map(|photo| {
            let thumbnail = Thumbnail::sized(ARTICLE_PICTURE);
            let size = media::photo_size_for(&photo.sizes, 2 * ARTICLE_PICTURE);
            thumbnail.show(size.map(|size| &size.photo));
            thumbnail.root.upcast()
        });
        let date = (article.publish_date > 0).then(|| format_day(article.publish_date));
        let source: Vec<&str> = [article.author.as_str(), date.as_deref().unwrap_or_default()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        let detail = if source.is_empty() {
            article.description.clone()
        } else {
            source.join(" • ")
        };
        let title = if article.title.is_empty() {
            &article.url
        } else {
            &article.title
        };
        let url = format!("{PAGE_SCHEME}{}", article.url);
        self.button_row(picture, title, &detail, &url)
    }

    fn button_row(
        &self,
        picture: Option<gtk::Widget>,
        title: &str,
        detail: &str,
        url: &str,
    ) -> gtk::Widget {
        let texts = column(2);
        texts.set_valign(gtk::Align::Center);
        texts.set_hexpand(true);
        for (text, class, lines) in [(title, "heading", 2), (detail, "page-credit", 2)] {
            if !text.is_empty() {
                let label = gtk::Label::builder()
                    .label(text)
                    .css_classes([class])
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .ellipsize(pango::EllipsizeMode::End)
                    .lines(lines)
                    .build();
                texts.append(&label);
            }
        }
        let row = gtk::Box::builder().spacing(12).build();
        row.append(&texts);
        if let Some(picture) = picture {
            row.append(&picture);
        }
        let button = gtk::Button::builder()
            .child(&row)
            .css_classes(["page-row"])
            .build();
        let (open, url) = (self.open.clone(), url.to_owned());
        button.connect_clicked(move |_| open(&url));
        button.upcast()
    }

    fn table(&mut self, table: &PageBlockTable) -> gtk::Widget {
        let grid = gtk::Grid::builder().css_classes(["page-table"]).build();
        if table.is_bordered {
            grid.add_css_class("bordered");
        }
        let is_wide = table.cells.iter().any(|row| row.len() > MAX_COLUMNS);
        // The columns that cells from the rows above still reach into, with the row they end in.
        let mut taken: HashMap<i32, i32> = HashMap::new();
        for (row, cells) in (0..).zip(&table.cells) {
            let mut column = 0;
            for cell in cells {
                while taken.get(&column).is_some_and(|end| *end > row) {
                    column += 1;
                }
                let (width, height) = (cell.colspan.max(1), cell.rowspan.max(1));
                let widget = self.cell(cell);
                if is_wide {
                    // Its height is measured at its smallest width.
                    let chars = widget.text().chars().count() as i32;
                    widget.set_width_chars(chars.min(CELL_WIDTH_CHARS));
                }
                if table.is_striped && row % 2 == 1 {
                    widget.add_css_class("striped");
                }
                grid.attach(&widget, column, row, width, height);
                for reached in column..column + width {
                    taken.insert(reached, row + height);
                }
                column += width;
            }
        }
        let shown: gtk::Widget = if is_wide {
            gtk::ScrolledWindow::builder()
                .vscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .child(&grid)
                .build()
                .upcast()
        } else {
            grid.upcast()
        };
        let caption = PageBlockCaption {
            text: table.caption.clone(),
            credit: RichText::RichTexts(Default::default()),
        };
        self.figure(&shown, &caption)
    }

    fn cell(&mut self, cell: &PageBlockTableCell) -> gtk::Label {
        let text = cell.text.as_ref().map(Text::of).unwrap_or_default();
        let label = self.markup(&text, "page-cell");
        label.set_max_width_chars(CELL_WIDTH_CHARS);
        label.set_hexpand(true);
        label.set_xalign(match cell.align {
            PageBlockHorizontalAlignment::Left => 0.0,
            PageBlockHorizontalAlignment::Center => 0.5,
            PageBlockHorizontalAlignment::Right => 1.0,
        });
        if cell.is_header {
            label.add_css_class("header");
        }
        label
    }
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

/// The space between a block and the one above.
fn gap_above(block: &PageBlock) -> i32 {
    match block {
        PageBlock::Anchor(_) => 0,
        PageBlock::AuthorDate(_) | PageBlock::Subtitle(_) => 8,
        PageBlock::Header(_) | PageBlock::Subheader(_) => 28,
        PageBlock::Divider | PageBlock::RelatedArticles(_) => 28,
        PageBlock::Paragraph(_) | PageBlock::List(_) => 14,
        _ => 20,
    }
}

/// In the photo's best size for a page: a chat shows it smaller.
fn photo_media(photo: &Photo) -> Option<Media> {
    let shown = media::photo_size_for(&photo.sizes, PICTURE_WIDTH)?;
    let media = media::photo_media(photo)?;
    Some(Media {
        image: Some(shown.photo.clone()),
        ..sized(media, shown.width, shown.height)
    })
}

fn sized(media: Media, width: i32, height: i32) -> Media {
    if width <= 0 || height <= 0 {
        return media;
    }
    let ratio = (f64::from(PICTURE_WIDTH) / f64::from(width)).min(1.0);
    let side = |side: i32| ((f64::from(side) * ratio).round() as i32).max(1);
    Media {
        size: (side(width), side(height)),
        ..media
    }
}
