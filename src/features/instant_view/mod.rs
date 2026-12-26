//! Instant View: Telegram's copy of a web page, in a window of its own.

mod blocks;
mod text;

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{PageBlock, WebPageInstantView as Answer};
use tdlib_rs::functions;
use tdlib_rs::types::WebPageInstantView;

use crate::components::links;
use crate::components::widgets::{icon_button, track_dark_style};
use crate::features::media::{self, viewer};
use crate::libs::format::views;
use crate::libs::tdlib::{self, TdError, call};
use blocks::{Builder, Shown};
use text::Target;

const WINDOW_SIZE: (i32, i32) = (760, 900);
const MIN_SIZE: (i32, i32) = (360, 300);
const TEXT_WIDTH: i32 = 640;

/// Opens the page behind a link. Links from it to chats go through the `msg.link` action of
/// `origin`.
pub fn present(origin: &impl IsA<gtk::Widget>, url: &str) {
    let navigation = adw::NavigationView::new();
    let window = adw::Window::builder()
        .title(gettext("Instant View"))
        .default_width(WINDOW_SIZE.0)
        .default_height(WINDOW_SIZE.1)
        .width_request(MIN_SIZE.0)
        .height_request(MIN_SIZE.1)
        .content(&navigation)
        .build();
    if let Some(parent) = origin.root().and_downcast::<gtk::Window>() {
        window.set_application(parent.application().as_ref());
    }
    track_dark_style(&window);

    let reader = Rc::new(Reader {
        origin: origin.clone().upcast(),
        navigation,
        pages: RefCell::default(),
    });
    let popped = Rc::downgrade(&reader);
    reader.navigation.connect_popped(move |_, _| {
        if let Some(page) = popped.upgrade().and_then(|r| r.pages.borrow_mut().pop()) {
            page.clear();
        }
    });
    add_keys(&window, &reader.navigation);
    reader.open(url);
    let closed = RefCell::new(Some(reader));
    window.connect_close_request(move |_| {
        if let Some(reader) = closed.take() {
            reader.pages.take().iter().for_each(|page| page.clear());
        }
        glib::Propagation::Proceed
    });
    window.present();
}

fn add_keys(window: &adw::Window, navigation: &adw::NavigationView) {
    let keys = gtk::EventControllerKey::new();
    let (target, navigation) = (window.downgrade(), navigation.downgrade());
    keys.connect_key_pressed(move |_, key, _, state| {
        let is_ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let (Some(window), Some(navigation)) = (target.upgrade(), navigation.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        match key {
            gdk::Key::Escape if !navigation.pop() => window.close(),
            gdk::Key::Escape => {}
            gdk::Key::w if is_ctrl => window.close(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

/// The window's pages, from the first one to the one that is shown.
struct Reader {
    origin: gtk::Widget,
    navigation: adw::NavigationView,
    pages: RefCell<Vec<Rc<Page>>>,
}

impl Reader {
    fn open(self: &Rc<Self>, url: &str) {
        let page = Page::new(url);
        let title = adw::WindowTitle::new(&gettext("Instant View"), &site(url));
        let browser = icon_button("ggram-globe-symbolic", &gettext("Open in Browser"));
        let opened = url.to_owned();
        browser.connect_clicked(move |button| links::launch(button, &opened));
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_end(&browser);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&page.scroller));
        let navigation_page = adw::NavigationPage::new(&toolbar, &gettext("Instant View"));

        let first = self.pages.borrow().is_empty();
        self.pages.borrow_mut().push(page.clone());
        if first {
            self.navigation
                .replace(std::slice::from_ref(&navigation_page));
        } else {
            self.navigation.push(&navigation_page);
        }

        let reader = Rc::downgrade(self);
        let url = url.to_owned();
        glib::spawn_future_local(async move {
            let view = fetch(url).await;
            let Some(reader) = reader.upgrade() else {
                return;
            };
            // The user may have gone back already.
            if !reader
                .pages
                .borrow()
                .iter()
                .any(|open| Rc::ptr_eq(open, &page))
            {
                return;
            }
            match view {
                Ok(view) => {
                    if let Some(name) = headline(&view.page_blocks) {
                        title.set_title(&name);
                        navigation_page.set_title(&name);
                    }
                    page.fill(&view, &reader);
                }
                Err(error) => page.show_error(&error),
            }
        });
    }

    fn follow(self: &Rc<Self>, page: &Page, uri: &str) {
        match text::target(uri) {
            Target::Place(name) => page.scroll_to(name),
            Target::Page(url) => self.open(url),
            Target::Chat(url) => {
                let _ = self
                    .origin
                    .activate_action("msg.link", Some(&url.to_variant()));
                if let Some(window) = self.origin.root().and_downcast::<gtk::Window>() {
                    window.present();
                }
            }
            Target::Web(url) => links::open(&page.scroller, url),
        }
    }
}

struct Page {
    url: String,
    scroller: gtk::ScrolledWindow,
    shown: RefCell<Shown>,
}

impl Page {
    fn new(url: &str) -> Rc<Self> {
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&adw::Spinner::new())
            .build();
        Rc::new(Self {
            url: url.to_owned(),
            scroller,
            shown: RefCell::default(),
        })
    }

    fn fill(self: &Rc<Self>, view: &WebPageInstantView, reader: &Rc<Reader>) {
        if view.page_blocks.is_empty() {
            return self.show_error(&TdError::NotFound);
        }
        let (weak_reader, weak_page) = (Rc::downgrade(reader), Rc::downgrade(self));
        let mut builder = Builder {
            shown: Shown::default(),
            open: Rc::new(move |uri| {
                if let (Some(reader), Some(page)) = (weak_reader.upgrade(), weak_page.upgrade()) {
                    reader.follow(&page, uri);
                }
            }),
        };
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["instant-page"])
            .build();
        if view.is_rtl {
            content.set_direction(gtk::TextDirection::Rtl);
        }
        builder.fill(&content, &view.page_blocks);
        if view.view_count > 0 {
            let count = gtk::Label::builder()
                .label(views(view.view_count))
                .css_classes(["page-credit"])
                .xalign(0.0)
                .margin_top(28)
                .build();
            content.append(&count);
        }
        self.shown.replace(builder.shown);
        self.add_media_actions(reader);

        let column = adw::Clamp::builder()
            .maximum_size(TEXT_WIDTH)
            .tightening_threshold(TEXT_WIDTH)
            .child(&content)
            .build();
        // A picture's smallest height is nothing, so the page takes the natural one.
        let viewport = gtk::Viewport::builder()
            .vscroll_policy(gtk::ScrollablePolicy::Natural)
            .scroll_to_focus(true)
            .focusable(true)
            .child(&column)
            .build();
        self.scroller.set_child(Some(&viewport));
        // For the arrow and page keys. The first link would take it otherwise.
        viewport.grab_focus();
    }

    /// The clicks on pictures and files come as the same actions as in a chat.
    fn add_media_actions(self: &Rc<Self>, reader: &Rc<Reader>) {
        let actions = gio::SimpleActionGroup::new();
        for (name, opens_viewer) in [("open-media", true), ("media-action", false)] {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
            let (page, reader) = (Rc::downgrade(self), Rc::downgrade(reader));
            action.connect_activate(move |_, number| {
                let index = number
                    .and_then(glib::Variant::get::<i64>)
                    .and_then(|number| usize::try_from(number - 1).ok());
                if let (Some(page), Some(reader), Some(index)) =
                    (page.upgrade(), reader.upgrade(), index)
                {
                    page.open_media(index, opens_viewer, &reader);
                }
            });
            actions.add_action(&action);
        }
        self.scroller.insert_action_group("msg", Some(&actions));
    }

    fn open_media(&self, index: usize, opens_viewer: bool, reader: &Rc<Reader>) {
        let shown = self.shown.borrow();
        let Some(clicked) = shown.media.get(index) else {
            return;
        };
        if let Some(link) = clicked.link.clone() {
            drop(shown);
            return reader.follow(self, &link);
        }
        let media = clicked.media.clone();
        let is_visual = media.kind.is_visual();
        // The pictures of the whole page, to leaf through.
        let is_leaf =
            |media: &&blocks::PageMedia| media.link.is_none() && media.media.kind.is_visual();
        let position = shown.media[..index].iter().filter(is_leaf).count();
        let gallery = shown
            .media
            .iter()
            .filter(is_leaf)
            .map(|media| media.media.clone())
            .collect();
        drop(shown);
        if (opens_viewer && is_visual) || media::press_button(&media, None, &self.scroller) {
            viewer::present_page(&self.scroller, gallery, position);
        }
    }

    fn scroll_to(&self, name: &str) {
        let adjustment = self.scroller.vadjustment();
        let shown = self.shown.borrow();
        let top = match shown.anchors.get(name) {
            Some(widget) => widget
                .compute_point(&self.scroller, &gtk::graphene::Point::zero())
                .map(|point| adjustment.value() + f64::from(point.y())),
            None => name.is_empty().then_some(0.0),
        };
        if let Some(top) = top {
            adjustment.set_value(top);
        }
    }

    fn show_error(&self, error: &TdError) {
        let button = gtk::Button::builder()
            .label(gettext("Open in Browser"))
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        let url = self.url.clone();
        button.connect_clicked(move |button| links::launch(button, &url));
        let status = adw::StatusPage::builder()
            .icon_name("ggram-error-symbolic")
            .title(gettext("This Page Can’t Be Shown"))
            .child(&button)
            .build();
        if *error != TdError::NotFound {
            status.set_description(Some(&glib::markup_escape_text(&error.to_string())));
        }
        self.scroller.set_child(Some(&status));
    }

    /// The widgets hold their downloads until then.
    fn clear(&self) {
        let shown = self.shown.take();
        shown.media.iter().for_each(|media| media.view.unbind());
        self.scroller.set_child(None::<&gtk::Widget>);
    }
}

async fn fetch(url: String) -> Result<WebPageInstantView, TdError> {
    let request = functions::get_web_page_instant_view(url, false, tdlib::client_id());
    call(request)
        .await
        .map(|Answer::WebPageInstantView(view)| view)
}

/// The page's own title.
fn headline(blocks: &[PageBlock]) -> Option<String> {
    blocks
        .iter()
        .find_map(|block| match block {
            PageBlock::Title(title) => Some(text::plain(&title.title)),
            _ => None,
        })
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
}

fn site(url: &str) -> String {
    glib::Uri::parse(url, glib::UriFlags::NONE)
        .ok()
        .and_then(|uri| uri.host())
        .map(|host| host.trim_start_matches("www.").to_owned())
        .unwrap_or_default()
}
