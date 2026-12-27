//! The widgets of an Instant View page or a rich message: one for each of its blocks.

pub mod formula;
mod frame;
pub mod text;

use std::collections::HashMap;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib, pango};
use relm4::{adw, gtk};
use tdlib_rs::enums::{ButtonStyle, PageBlock, PageBlockHorizontalAlignment, RichText};
use tdlib_rs::types::{
    InlineButton, PageBlockButtonRow, PageBlockCaption, PageBlockListItem, PageBlockRelatedArticle,
    PageBlockTable, PageBlockTableCell, Photo,
};

use crate::components::custom_emoji::{EmojiLabel, Places, SIDE};
use crate::components::message_bubble::bubble_media::MediaContent;
use crate::components::message_bubble::stats::Stamp;
use crate::components::thumbnail::Thumbnail;
use crate::features::media::viewer;
use crate::features::media::{self, Media, MediaKind};
use crate::libs::format::format_day;
use crate::modules::rich_message;
use frame::Frame;
use text::{PAGE_SCHEME, Text, button_link};

/// Pictures are decoded for the page's full width on a screen with twice the pixels.
const PICTURE_WIDTH: i32 = 1280;
/// As in the other bubbles.
const MESSAGE_PICTURE: i32 = 432;
const ARTICLE_PICTURE: i32 = 64;
const CELL_WIDTH_CHARS: i32 = 32;
/// Tables with more columns scroll sideways.
const MAX_COLUMNS: usize = 4;
const MAP_ZOOM: i32 = 15;
/// Expandable quotes start with this many.
const QUOTE_LINES: i32 = 3;
/// A message's text wraps like that of the other bubbles, see `MessageRow::setup`.
const MESSAGE_CHARS: (i32, i32) = (10, 50);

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

pub type OnLabel = Rc<dyn Fn(&gtk::Label)>;

pub struct Builder {
    pub shown: Shown,
    /// A click on a link.
    pub open: Rc<dyn Fn(&str)>,
    /// Set in a message, whose labels get it for their selection.
    pub on_label: Option<OnLabel>,
}

impl Builder {
    pub fn fill(&mut self, root: &gtk::Box, blocks: &[PageBlock]) {
        for block in blocks {
            let Some(widget) = self.block(block) else {
                continue;
            };
            if root.first_child().is_some() {
                let gap = gap_above(block);
                let is_message = self.on_label.is_some();
                widget.set_margin_top(if is_message { gap / 2 } else { gap });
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
                    let label = marker(item);
                    labels.add_widget(&label);
                    let content = column(0);
                    content.set_hexpand(true);
                    self.fill(&content, &item.blocks);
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
                self.fill(&quote, &block.blocks);
                self.credit(&quote, block.credit.as_ref());
                Some(quote.upcast())
            }
            Block::ExpandableBlockQuote(block) => {
                let quote = column(4);
                quote.add_css_class("page-quote");
                let content = column(0);
                self.fill(&content, &block.blocks);
                self.credit(&content, block.credit.as_ref());
                fold(&quote, &content, &block.blocks);
                Some(quote.upcast())
            }
            Block::PullQuote(block) => {
                let quote = column(4);
                self.append(&quote, &block.text, "page-pull-quote");
                self.credit(&quote, block.credit.as_ref());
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
                let audio = self.media(media::audio_media(&block.audio), None);
                Some(self.figure(&audio, &block.caption))
            }
            Block::VoiceNote(block) => {
                let voice = self.media(media::voice_media(&block.voice_note), None);
                Some(self.figure(&voice, &block.caption))
            }
            Block::Document(block) => {
                let file = self.media(media::document_media(&block.document), None);
                Some(self.figure(&file, &block.caption))
            }
            Block::SectionHeading(block) => {
                const SIZES: [&str; 6] = [
                    "page-h1", "page-h2", "page-h3", "page-h4", "page-h5", "page-h6",
                ];
                self.label(&block.text, SIZES[(block.size.clamp(1, 6) - 1) as usize])
            }
            Block::Thinking(block) => self.label(&block.text, "page-thinking"),
            Block::MathematicalExpression(block) => Some(math(&block.expression)),
            Block::ButtonRow(block) => Some(self.buttons(block)),
            Block::Unsupported => {
                let label = gtk::Label::builder()
                    .label(gettext("Unsupported message"))
                    .css_classes(["page-caption"])
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                Some(label.upcast())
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
                self.fill(&post, &block.blocks);
                Some(self.figure(&post.upcast(), &block.caption))
            }
            Block::Collage(block) => {
                let collage = self.collage(&block.blocks);
                Some(self.figure(&collage, &block.caption))
            }
            Block::Slideshow(block) => {
                let slides = self.slideshow(&block.blocks);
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
                self.fill(&content, &block.blocks);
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
        Some(self.markup(&text, class).1)
    }

    /// The label and the widget it is in.
    fn markup(&mut self, text: &Text, class: &str) -> (gtk::Label, gtk::Widget) {
        let label = gtk::Label::builder()
            .css_classes([class])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .build();
        label.set_markup(&text.markup);
        let open = self.open.clone();
        label.connect_activate_link(move |_, uri| {
            open(uri);
            glib::Propagation::Stop
        });
        if let Some(on_label) = &self.on_label {
            let (min, max) = MESSAGE_CHARS;
            let is_long = label.text().chars().count() >= 2 * min as usize;
            label.set_width_chars(if is_long { min } else { -1 });
            label.set_max_width_chars(max);
            on_label(&label);
        }
        let root: gtk::Widget = if text.places == Places::default() {
            label.clone().upcast()
        } else {
            let pictures = EmojiLabel::new(&label, SIDE);
            pictures.bind(text.places.clone());
            pictures.uncover_on_click(|| true);
            pictures.root.upcast()
        };
        for name in &text.anchors {
            self.add_anchor(name, &root);
        }
        (label, root)
    }

    fn credit(&mut self, root: &gtk::Box, credit: Option<&RichText>) {
        if let Some(credit) = credit {
            self.append(root, credit, "page-caption");
        }
    }

    fn buttons(&self, row: &PageBlockButtonRow) -> gtk::Widget {
        let (align, is_even) = match &row.align {
            None => (gtk::Align::Fill, true),
            Some(PageBlockHorizontalAlignment::Left) => (gtk::Align::Start, false),
            Some(PageBlockHorizontalAlignment::Center) => (gtk::Align::Center, false),
            Some(PageBlockHorizontalAlignment::Right) => (gtk::Align::End, false),
        };
        let buttons = gtk::Box::builder()
            .spacing(6)
            .homogeneous(is_even)
            .halign(align)
            .build();
        for button in &row.buttons {
            buttons.append(&self.button(button));
        }
        buttons.upcast()
    }

    /// One that needs its bot is there, but can't be pressed.
    fn button(&self, button: &InlineButton) -> gtk::Button {
        let text = Text::of(&button.text);
        let label = gtk::Label::builder()
            .use_markup(true)
            .label(&text.markup)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let pictures = EmojiLabel::new(&label, SIDE);
        pictures.bind(text.places);
        let shown = gtk::Button::builder()
            .child(&pictures.root)
            .css_classes(["page-button"])
            .build();
        if let Some(class) = style_class(&button.style) {
            shown.add_css_class(class);
        }
        match button_link(button) {
            Some(uri) => {
                let open = self.open.clone();
                shown.connect_clicked(move |_| open(&uri));
            }
            None => shown.set_sensitive(false),
        }
        shown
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
        Some(self.markup(&text, "page-caption").1)
    }

    fn figure(&mut self, content: &gtk::Widget, caption: &Option<PageBlockCaption>) -> gtk::Widget {
        let Some(caption) = caption else {
            return content.clone();
        };
        let figure = column(8);
        figure.append(content);
        self.append(&figure, &caption.text, "page-caption");
        if let Some(credit) = &caption.credit {
            self.append(&figure, credit, "page-credit");
        }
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
        view.bind(number, Some(&media), false, &Stamp::default());
        let widget: gtk::Widget = if media.kind.is_visual() {
            view.picture_box.set_size_request(-1, -1);
            view.picture_box.set_cursor_from_name(Some("pointer"));
            let (width, height) = media.size;
            let size = if self.on_label.is_some() {
                media::fit_box(width, height, MESSAGE_PICTURE)
            } else {
                (width, height)
            };
            Frame::new(&view.picture_box, size).upcast()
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
            let size = media::photo_size_for(&photo.sizes, ARTICLE_PICTURE);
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
        if table.is_compact {
            grid.add_css_class("compact");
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
                let (label, widget) = self.cell(cell);
                if is_wide {
                    // Its height is measured at its smallest width.
                    let chars = label.text().chars().count() as i32;
                    label.set_width_chars(chars.min(CELL_WIDTH_CHARS));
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
        let caption = table
            .caption
            .clone()
            .map(|text| PageBlockCaption { text, credit: None });
        self.figure(&shown, &caption)
    }

    fn cell(&mut self, cell: &PageBlockTableCell) -> (gtk::Label, gtk::Widget) {
        let text = cell.text.as_ref().map(Text::of).unwrap_or_default();
        let (label, root) = self.markup(&text, "page-text");
        root.add_css_class("page-cell");
        label.set_max_width_chars(CELL_WIDTH_CHARS);
        label.set_hexpand(true);
        label.set_xalign(match cell.align {
            PageBlockHorizontalAlignment::Left => 0.0,
            PageBlockHorizontalAlignment::Center => 0.5,
            PageBlockHorizontalAlignment::Right => 1.0,
        });
        if cell.is_header {
            root.add_css_class("header");
        }
        (label, root)
    }
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn marker(item: &PageBlockListItem) -> gtk::Widget {
    if !item.has_checkbox {
        let label = gtk::Label::builder()
            .label(if item.value == 0 { "•" } else { &item.label })
            .css_classes(["page-text"])
            .xalign(1.0)
            .valign(gtk::Align::Start)
            .build();
        return label.upcast();
    }
    // Only its author changes it, by editing the message.
    gtk::CheckButton::builder()
        .active(item.is_checked)
        .can_target(false)
        .focusable(false)
        .valign(gtk::Align::Start)
        .css_classes(["page-check"])
        .build()
        .upcast()
}

/// Starts a long quote folded, with a button under it.
fn fold(quote: &gtk::Box, content: &gtk::Box, blocks: &[PageBlock]) {
    let text = rich_message::flatten(blocks).text;
    let is_long = text.lines().count() > QUOTE_LINES as usize
        || text.chars().count() > (QUOTE_LINES * MESSAGE_CHARS.1) as usize;
    if !is_long {
        return quote.append(content);
    }
    // In one paragraph: `lines` counts in each.
    let start = gtk::Label::builder()
        .label(text.replace('\n', " "))
        .css_classes(["page-text"])
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .ellipsize(pango::EllipsizeMode::End)
        .lines(QUOTE_LINES)
        .max_width_chars(MESSAGE_CHARS.1)
        .build();
    content.set_visible(false);
    let button = gtk::Button::builder()
        .label(gettext("Show More"))
        .css_classes(["flat", "page-quote-button"])
        .halign(gtk::Align::Start)
        .build();
    let (full, short) = (content.downgrade(), start.downgrade());
    button.connect_clicked(move |button| {
        if let (Some(full), Some(short)) = (full.upgrade(), short.upgrade()) {
            let opens = !full.get_visible();
            full.set_visible(opens);
            short.set_visible(!opens);
            button.set_label(&if opens {
                gettext("Show Less")
            } else {
                gettext("Show More")
            });
        }
    });
    quote.append(&start);
    quote.append(content);
    quote.append(&button);
}

/// Its source, when it isn't valid.
pub fn math(expression: &str) -> gtk::Widget {
    let Some(formula) = formula::widget(expression) else {
        return gtk::Label::builder()
            .label(expression)
            .css_classes(["page-code"])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .build()
            .upcast();
    };
    gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .child(&formula)
        .build()
        .upcast()
}

fn style_class(style: &ButtonStyle) -> Option<&'static str> {
    match style {
        ButtonStyle::Default => None,
        ButtonStyle::Primary => Some("blue"),
        ButtonStyle::Danger => Some("red"),
        ButtonStyle::Success => Some("green"),
        ButtonStyle::Link => Some("link"),
    }
}

impl Shown {
    /// Opens the picture at `index` in the viewer, with the others of the page to leaf
    /// through, or plays or downloads what is there. The link when it has one.
    pub fn open(&self, index: usize, opens_viewer: bool, parent: &gtk::Widget) -> Option<String> {
        let clicked = self.media.get(index)?;
        if let Some(link) = &clicked.link {
            return Some(link.clone());
        }
        let is_visual = clicked.media.kind.is_visual();
        if (opens_viewer && is_visual) || media::press_button(&clicked.media, None, parent) {
            let is_leaf = |media: &&PageMedia| media.link.is_none() && media.media.kind.is_visual();
            let position = self.media[..index].iter().filter(is_leaf).count();
            let gallery = self.media.iter().filter(is_leaf);
            let gallery = gallery.map(|media| media.media.clone()).collect();
            viewer::present_page(parent, gallery, position);
        }
        None
    }

    /// Ends the downloads that the widgets hold.
    pub fn clear(&self) {
        self.media.iter().for_each(|media| media.view.unbind());
    }
}

/// The clicks on pictures and files come as the same actions as in a chat, with the number of
/// the picture: `on_click` gets its index and whether it opens the viewer.
pub fn add_media_actions(root: &impl IsA<gtk::Widget>, on_click: impl Fn(usize, bool) + 'static) {
    let on_click = Rc::new(on_click);
    let actions = gio::SimpleActionGroup::new();
    for (name, opens_viewer) in [("open-media", true), ("media-action", false)] {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
        let on_click = on_click.clone();
        action.connect_activate(move |_, number| {
            let number = number.and_then(glib::Variant::get::<i64>);
            if let Some(index) = number.and_then(|number| usize::try_from(number - 1).ok()) {
                on_click(index, opens_viewer);
            }
        });
        actions.add_action(&action);
    }
    root.insert_action_group("msg", Some(&actions));
}

/// The space between a block and the one above.
fn gap_above(block: &PageBlock) -> i32 {
    match block {
        PageBlock::Anchor(_) => 0,
        PageBlock::AuthorDate(_) | PageBlock::Subtitle(_) => 8,
        PageBlock::Header(_) | PageBlock::Subheader(_) | PageBlock::SectionHeading(_) => 28,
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
