//! Photos and videos over the whole window. The picture flies out of the chat and back into it.

pub(super) mod film;
mod flight;
mod gallery;
mod photo;
pub mod pip;
mod video;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{RelmWidgetExt, adw, gtk};
use tdlib_rs::enums::{self, Chat, InputChatPhoto, MessageSender, User};
use tdlib_rs::functions;
use tdlib_rs::types::InputChatPhotoPrevious;

pub(super) use gallery::{Gallery, Item};

use super::downloads::{self, Watch};
use super::{self as media, Media, MediaKind, MediaState, playback, save};
use crate::components::name_tag;
use crate::components::widgets::{confirm, icon_button, menu_button};
use crate::libs::format::{format_day, format_time};
use crate::libs::keyboard_layout::latin;
use crate::libs::tdlib::{self, TdError, call};
use crate::modules::rich_text;
use film::Film;
use flight::{Flight, Place};
use gallery::{Located, Neighbours, fetch_located, locate_photo};
use photo::{Photo, Room};

/// On the overlay that covers a window with the viewer.
pub const STAGE_CLASS: &str = "viewer-stage";
/// Shows a message in its chat; takes the ids of both.
const SHOW_MESSAGE_ACTION: &str = "win.show-message";

/// The window's side of it.
pub fn show_message_action(on_show: impl Fn(i64, i64) + 'static) -> gio::SimpleAction {
    let name = SHOW_MESSAGE_ACTION.trim_start_matches("win.");
    let action = gio::SimpleAction::new(name, Some(&<(i64, i64)>::static_variant_type()));
    action.connect_activate(move |_, ids| {
        if let Some((chat_id, message_id)) = ids.and_then(|ids| ids.get::<(i64, i64)>()) {
            on_show(chat_id, message_id);
        }
    });
    action
}

const SAVE_ACTION: &str = "save";
const COPY_ACTION: &str = "copy";
const BAR_HEIGHT: i32 = 56;
const CAPTION_LINES: usize = 6;
const CAPTION_CHARS: usize = 100;
const BUTTON_ROOM: i32 = 72;
/// Below it the buttons at the sides lie over the picture.
const WIDE: i32 = 700;
const FLIGHT_MS: u32 = 260;
const PICTURE_RADIUS: f32 = 12.0;
/// How far a picture has to be pulled up or down to let go of it.
const PULL_TO_CLOSE: f64 = 90.0;
const PULL_START: f64 = 10.0;
const SWIPE_TO_NEXT: f64 = 90.0;

thread_local! {
    static OPEN: RefCell<Weak<Viewer>> = RefCell::default();
}

/// The name of the widget that shows the picture of a message, which the viewer opens from.
pub fn picture_name(message_id: i64) -> String {
    format!("media-{message_id}")
}

/// Opens a photo or video of `chat_id`, with the chat's other photos and videos as the gallery.
/// A file that isn't local yet downloads with the user's priority.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    message_id: i64,
    media: &Media,
    caption: &str,
) {
    present_at(parent, chat_id, message_id, media, caption, None);
}

/// The same, with a video that starts at `start`.
pub fn present_at(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    message_id: i64,
    media: &Media,
    caption: &str,
    start: Option<Duration>,
) {
    let item = Item {
        id: message_id,
        media: media.clone(),
        caption: caption.to_owned(),
        date: 0,
        sender: None,
        can_save: false,
    };
    open_at(parent, Gallery::Chat(chat_id), item, start);
}

/// Shows a photo or video that isn't a message's, among the others of the same page.
pub fn present_page(parent: &impl IsA<gtk::Widget>, media: Vec<Media>, index: usize) {
    let items: Vec<Item> = media
        .into_iter()
        .zip(1..)
        .map(|(media, id)| page_item(media, id))
        .collect();
    let Some(shown) = items.get(index).cloned() else {
        return;
    };
    open(parent, Gallery::Page(items), shown);
}

/// One video that isn't a message's, from `start` on.
pub fn present_page_at(parent: &impl IsA<gtk::Widget>, media: Media, start: Duration) {
    let item = page_item(media, 1);
    open_at(parent, Gallery::Page(vec![item.clone()]), item, Some(start));
}

fn page_item(media: Media, id: i64) -> Item {
    Item {
        id,
        media,
        caption: String::new(),
        date: 0,
        sender: None,
        can_save: true,
    }
}

/// Closes the viewer at once: something else takes the window.
pub fn dismiss() {
    if let Some(viewer) = OPEN.with_borrow(Weak::upgrade) {
        viewer.leave();
    }
}

/// `Ctrl+R` belongs to the viewer while it is open. Whether there was one.
pub fn turn_shown() -> bool {
    let viewer = OPEN.with_borrow(Weak::upgrade);
    let is_open = viewer.filter(|viewer| !viewer.is_closing.get());
    if let Some(viewer) = &is_open {
        viewer.turn();
    }
    is_open.is_some()
}

pub(super) fn open(parent: &impl IsA<gtk::Widget>, gallery: Gallery, item: Item) {
    open_at(parent, gallery, item, None);
}

fn open_at(parent: &impl IsA<gtk::Widget>, gallery: Gallery, item: Item, start: Option<Duration>) {
    dismiss();
    let Some(viewer) = Viewer::new(parent.upcast_ref(), gallery) else {
        return;
    };
    OPEN.with_borrow_mut(|open| *open = Rc::downgrade(&viewer));
    viewer.start_at.set(start);
    viewer.start(item);
}

/// What holds the viewer: the window's own overlay, or a dialog where another one is open, which
/// would cover the overlay.
enum Layer {
    Stage(gtk::Overlay),
    Dialog(adw::Dialog),
}

impl Layer {
    fn of(parent: &gtk::Widget) -> Option<Self> {
        let window = parent.root()?;
        let content = window
            .downcast_ref::<adw::ApplicationWindow>()
            .and_then(|window| window.content())
            .or_else(|| window.downcast_ref::<adw::Window>()?.content());
        let stage = content
            .and_downcast::<gtk::Overlay>()
            .filter(|overlay| overlay.has_css_class(STAGE_CLASS))
            .filter(|_| parent.ancestor(adw::Dialog::static_type()).is_none());
        Some(stage.map_or_else(
            || {
                Self::Dialog(
                    adw::Dialog::builder()
                        .title(gettext("Media"))
                        .content_width(window.width())
                        .content_height(window.height())
                        .css_classes(["viewer-dialog"])
                        .build(),
                )
            },
            Self::Stage,
        ))
    }
}

type Run = fn(&Rc<Viewer>);

/// How the picture is moved right now.
#[derive(Clone, Copy, PartialEq)]
enum Pull {
    None,
    /// Too little to tell where to.
    Undecided,
    /// Up or down, away from the window.
    Away,
}

struct Viewer {
    layer: Layer,
    root: gtk::Overlay,
    flight: Flight,
    animation: RefCell<Option<adw::TimedAnimation>>,
    stack: gtk::Stack,
    chrome: [gtk::Widget; 4],
    title: adw::WindowTitle,
    previous: gtk::Button,
    next: gtk::Button,
    zoom: gtk::Box,
    caption: gtk::Label,
    more: gtk::MenuButton,
    save_action: gio::SimpleAction,
    copy_action: gio::SimpleAction,
    /// For the user's own earlier photos.
    set_main: gtk::Button,
    loading: gtk::Box,
    progress: gtk::ProgressBar,
    toasts: adw::ToastOverlay,
    parent: gtk::Widget,
    /// The focus before.
    focus: Option<gtk::Widget>,
    gallery: Gallery,
    shown: RefCell<Option<Item>>,
    photo: RefCell<Option<Photo>>,
    film: RefCell<Option<Rc<Film>>>,
    /// Where the first video starts.
    start_at: Cell<Option<Duration>>,
    /// The picture in the chat that the shown one stands for: hidden meanwhile.
    lifted: RefCell<Option<gtk::Widget>>,
    neighbours: RefCell<Neighbours<Item>>,
    /// Bumped by every item shown, so a late answer for an earlier item is ignored.
    generation: Cell<u64>,
    watch: RefCell<Option<Watch>>,
    pull: Cell<Pull>,
    pulled: Cell<(f64, f64)>,
    is_closing: Cell<bool>,
    /// Only the video shows, on the whole screen.
    is_full: Cell<bool>,
}

impl Viewer {
    fn new(parent: &gtk::Widget, gallery: Gallery) -> Option<Rc<Self>> {
        let layer = Layer::of(parent)?;
        let flight = Flight::default();
        let air = gtk::Picture::builder()
            .paintable(&flight)
            .content_fit(gtk::ContentFit::Fill)
            .can_target(false)
            .build();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::None)
            .transition_duration(FLIGHT_MS)
            .opacity(0.0)
            .build();

        let title = adw::WindowTitle::new("", "");
        let header = adw::HeaderBar::builder()
            .title_widget(&title)
            .css_classes(["viewer-bar"])
            .valign(gtk::Align::Start)
            .build();
        let back = icon_button("ggram-back-symbolic", &gettext("Back"));
        header.pack_start(&back);
        let more = gtk::MenuButton::builder()
            .icon_name("ggram-more-symbolic")
            .tooltip_text(gettext("More"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        header.pack_end(&more);
        let zoom = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let zoom_out = icon_button("ggram-zoom-out-symbolic", &gettext("Zoom Out"));
        let zoom_in = icon_button("ggram-zoom-in-symbolic", &gettext("Zoom In"));
        let turn = icon_button("ggram-rotate-symbolic", &gettext("Rotate"));
        zoom.append(&turn);
        zoom.append(&zoom_out);
        zoom.append(&zoom_in);
        header.pack_end(&zoom);
        let set_main = gtk::Button::builder()
            .label(gettext("Set as Main Photo"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        header.pack_end(&set_main);

        let caption = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .justify(gtk::Justification::Center)
            .css_classes(["viewer-caption"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .can_target(false)
            .build();
        let previous = side_button("ggram-back-symbolic", &gettext("Previous"));
        previous.set_halign(gtk::Align::Start);
        let next = side_button("ggram-forward-arrow-symbolic", &gettext("Next"));
        next.set_halign(gtk::Align::End);

        let progress = gtk::ProgressBar::builder().width_request(160).build();
        let loading = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .css_classes(["viewer-loading"])
            .can_target(false)
            .visible(false)
            .build();
        loading.append(&adw::Spinner::builder().height_request(32).build());
        loading.append(&progress);

        let root = gtk::Overlay::builder()
            .child(&air)
            .focusable(true)
            .css_classes(["viewer"])
            .build();
        root.update_property(&[gtk::accessible::Property::Label(&gettext("Media"))]);
        root.add_overlay(&stack);
        root.add_overlay(&loading);
        root.add_overlay(&previous);
        root.add_overlay(&next);
        root.add_overlay(&caption);
        root.add_overlay(&header);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&root));

        let viewer = Rc::new(Self {
            focus: parent.root().and_then(|root| root.focus()),
            layer,
            flight,
            animation: RefCell::default(),
            chrome: [
                header.upcast(),
                caption.clone().upcast(),
                previous.clone().upcast(),
                next.clone().upcast(),
            ],
            root,
            stack,
            title,
            previous,
            next,
            zoom,
            caption,
            more,
            save_action: gio::SimpleAction::new(SAVE_ACTION, None),
            copy_action: gio::SimpleAction::new(COPY_ACTION, None),
            set_main,
            loading,
            progress,
            toasts,
            parent: parent.clone(),
            gallery,
            shown: RefCell::default(),
            photo: RefCell::default(),
            film: RefCell::default(),
            start_at: Cell::default(),
            lifted: RefCell::default(),
            neighbours: RefCell::default(),
            generation: Cell::default(),
            watch: RefCell::default(),
            pull: Cell::new(Pull::None),
            pulled: Cell::default(),
            is_closing: Cell::default(),
            is_full: Cell::default(),
        });

        viewer.on_click(&back, |viewer| viewer.close());
        viewer.on_click(&viewer.previous, |viewer| viewer.go(false));
        viewer.on_click(&viewer.next, |viewer| viewer.go(true));
        viewer.on_click(&viewer.set_main, |viewer| viewer.make_main());
        viewer.on_click(&turn, |viewer| viewer.turn());
        viewer.on_click(&zoom_out, |viewer| viewer.step_zoom(false));
        viewer.on_click(&zoom_in, |viewer| viewer.step_zoom(true));
        viewer.fill_more_menu();
        viewer.add_keys();
        viewer.add_pulling();
        Some(viewer)
    }

    fn on_click(self: &Rc<Self>, button: &gtk::Button, run: Run) {
        let viewer = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(viewer) = viewer.upgrade() {
                run(&viewer);
            }
        });
    }

    /// Puts the viewer over the window. It owns itself from here until `leave`.
    fn start(self: &Rc<Self>, item: Item) {
        match &self.layer {
            Layer::Stage(stage) => {
                if let Some(covered) = stage.child() {
                    covered.set_can_focus(false);
                    covered.set_can_target(false);
                }
                stage.add_overlay(&self.toasts);
                self.follow_window();
                let kept = RefCell::new(Some(self.clone()));
                self.toasts.connect_unrealize(move |_| {
                    kept.take();
                });
            }
            Layer::Dialog(dialog) => {
                dialog.set_child(Some(&self.toasts));
                let kept = RefCell::new(Some(self.clone()));
                dialog.connect_closed(move |_| {
                    if let Some(viewer) = kept.take() {
                        viewer.release();
                    }
                });
                dialog.present(Some(&self.parent));
            }
        }
        self.root.grab_focus();

        let source = self.source_of(&item);
        let picture = source.as_ref().and_then(picture_in);
        self.show_item(item, picture.clone(), gtk::StackTransitionType::None);
        let to = self.fitted_place();
        if let Layer::Dialog(_) = self.layer {
            self.flight.move_to(to);
            return self.land();
        }
        let from = source
            .as_ref()
            .and_then(|source| self.place_of(source))
            .unwrap_or(Place {
                opacity: 0.0,
                shade: 0.0,
                ..to.scaled(0.92)
            });
        self.flight.set_picture(picture);
        self.lift(source);
        self.fly(from, to, |viewer| viewer.land());
    }

    /// The desktop has ways of its own to leave full screen.
    fn follow_window(self: &Rc<Self>) {
        let Some(window) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let viewer = Rc::downgrade(self);
        let handler = window.connect_fullscreened_notify(move |window| {
            if let Some(viewer) = viewer.upgrade()
                && !window.is_fullscreen()
            {
                viewer.set_full(false);
            }
        });
        let handler = RefCell::new(Some(handler));
        self.toasts.connect_unrealize(move |_| {
            if let Some(handler) = handler.take() {
                window.disconnect(handler);
            }
        });
    }

    /// Shows the page in place of the picture that arrived there.
    fn land(&self) {
        self.stack.set_opacity(1.0);
        self.flight.set_picture(None);
        self.fade_chrome(1.0);
    }

    fn fade_chrome(&self, opacity: f32) {
        for part in &self.chrome {
            part.set_opacity(opacity.into());
        }
    }

    fn fly(self: &Rc<Self>, from: Place, to: Place, on_end: impl Fn(&Rc<Self>) + 'static) {
        let viewer = Rc::downgrade(self);
        let target = adw::CallbackAnimationTarget::new(move |progress| {
            if let Some(viewer) = viewer.upgrade() {
                let place = from.between(to, progress as f32);
                viewer.fade_chrome(place.shade);
                viewer.flight.move_to(place);
            }
        });
        let animation = adw::TimedAnimation::builder()
            .widget(&self.root)
            .value_from(0.0)
            .value_to(1.0)
            .duration(FLIGHT_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build();
        let viewer = Rc::downgrade(self);
        animation.connect_done(move |_| {
            if let Some(viewer) = viewer.upgrade() {
                on_end(&viewer);
            }
        });
        if let Some(running) = self.animation.replace(Some(animation.clone())) {
            running.pause();
        }
        animation.play();
    }

    /// The window's size: the viewer has none of its own until it is laid out.
    fn window_size(&self) -> (i32, i32) {
        match &self.layer {
            Layer::Dialog(dialog) if self.root.width() == 0 => {
                (dialog.content_width(), dialog.content_height())
            }
            Layer::Stage(stage) => (stage.width(), stage.height()),
            Layer::Dialog(_) => (self.root.width(), self.root.height()),
        }
    }

    fn room(&self) -> Room {
        if self.is_full.get() {
            return Room { sides: 0, ends: 0 };
        }
        let (width, _) = self.window_size();
        let (_, caption, ..) = if self.caption.is_visible() {
            self.caption.measure(gtk::Orientation::Vertical, width)
        } else {
            (0, 0, -1, -1)
        };
        Room {
            sides: if width >= WIDE { BUTTON_ROOM } else { 0 },
            ends: BAR_HEIGHT.max(caption),
        }
    }

    fn fitted_place(&self) -> Place {
        let photo = self.photo.borrow().as_ref().map(Photo::size);
        let size = photo.unwrap_or_else(|| {
            let shown = self.shown.borrow();
            shown.as_ref().map_or((1, 1), |item| item.media.natural)
        });
        Place::fitted(size, self.room().area(self.window_size()))
    }

    /// The widget in the window below that shows the item, if it can be seen.
    fn source_of(&self, item: &Item) -> Option<gtk::Widget> {
        let widget = match self.gallery {
            Gallery::Chat(_) => {
                let name = picture_name(item.id);
                let root = self.parent.root()?;
                find(root.upcast_ref(), &|widget| name_tag::is(widget, &name))?
            }
            Gallery::Photos(_) => find(&self.parent, &|widget| widget.is::<adw::Avatar>())?,
            Gallery::Page(_) => return None,
        };
        self.place_of(&widget).map(|_| widget)
    }

    fn place_of(&self, widget: &gtk::Widget) -> Option<Place> {
        let Layer::Stage(stage) = &self.layer else {
            return None;
        };
        let bounds = widget.compute_bounds(stage)?;
        // Scrolled out of its list, a picture has no place to come from.
        let list = widget.ancestor(gtk::ScrolledWindow::static_type())?;
        let is_seen = list
            .compute_bounds(stage)?
            .intersection(&bounds)
            .is_some_and(|seen| seen.height() > bounds.height() / 4.0);
        is_seen.then(|| Place {
            x: bounds.x(),
            y: bounds.y(),
            width: bounds.width(),
            height: bounds.height(),
            radius: if widget.is::<adw::Avatar>() {
                bounds.width() / 2.0
            } else {
                PICTURE_RADIUS
            },
            opacity: 1.0,
            shade: 0.0,
        })
    }

    /// Hides the picture in the chat, as if it were the one that flies.
    fn lift(&self, widget: Option<gtk::Widget>) {
        if let Some(widget) = &widget {
            widget.set_opacity(0.0);
        }
        if let Some(before) = self.lifted.replace(widget.clone())
            && Some(&before) != widget.as_ref()
        {
            before.set_opacity(1.0);
        }
    }

    fn close(self: &Rc<Self>) {
        if self.is_closing.replace(true) {
            return;
        }
        self.set_full(false);
        if let Layer::Dialog(dialog) = &self.layer {
            dialog.close();
            return;
        }
        let shown = self.shown.borrow().clone();
        let source = shown.as_ref().and_then(|item| self.source_of(item));
        // On the way in, or pulled away, it is in the air already.
        let from = if self.flight.has_picture() {
            self.flight.place()
        } else {
            let photo = self.photo.borrow().as_ref().and_then(Photo::paintable);
            let still = photo.or_else(|| source.as_ref().and_then(picture_in));
            self.flight.set_picture(still);
            None
        };
        let from = from.unwrap_or_else(|| self.fitted_place());
        self.stack.set_opacity(0.0);
        self.loading.set_visible(false);
        self.clear_pages();
        self.lift(source.clone());
        let to = source
            .and_then(|source| self.place_of(&source))
            .unwrap_or(Place {
                opacity: 0.0,
                shade: 0.0,
                ..from.scaled(0.92)
            });
        self.fly(from, to, |viewer| viewer.leave());
    }

    fn leave(&self) {
        self.release();
        match &self.layer {
            Layer::Stage(stage) => {
                if let Some(covered) = stage.child() {
                    covered.set_can_focus(true);
                    covered.set_can_target(true);
                }
                if let Some(focus) = &self.focus {
                    focus.grab_focus();
                }
                if self.toasts.parent().is_some() {
                    stage.remove_overlay(&self.toasts);
                }
            }
            Layer::Dialog(dialog) => dialog.force_close(),
        }
    }

    /// Ends the download interest and the sound, and gives the picture back.
    fn release(&self) {
        self.is_closing.set(true);
        self.set_full(false);
        self.watch.take();
        if let Some(animation) = self.animation.take() {
            animation.pause();
        }
        self.clear_pages();
        self.lift(None);
        pip::hold(false);
    }

    fn show_item(
        self: &Rc<Self>,
        item: Item,
        first: Option<gdk::Paintable>,
        transition: gtk::StackTransitionType,
    ) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.set_neighbours(Neighbours::default());
        self.shown.replace(Some(item.clone()));
        self.describe(&item, None);
        self.load(&item.media, first, transition);

        match &self.gallery {
            Gallery::Chat(chat_id) => self.locate(*chat_id, item.id, generation),
            Gallery::Photos(photos) => {
                if let Some(located) = locate_photo(&photos.items.borrow(), item.id) {
                    self.set_main
                        .set_visible(photos.is_mine && located.position > 1);
                    self.apply(located, &item);
                }
            }
            Gallery::Page(items) => {
                if let Some(located) = locate_photo(items, item.id) {
                    self.apply(located, &item);
                }
            }
        }
    }

    fn describe(&self, item: &Item, count: Option<String>) {
        let caption = rich_text::plain(&item.caption);
        let caption = rich_text::first_lines(&caption, CAPTION_LINES, CAPTION_CHARS);
        self.caption.set_label(&caption.text);
        self.caption.set_visible(!item.caption.is_empty());
        let date = (item.date != 0).then(|| {
            gettext("{day} at {time}")
                .replace("{day}", &format_day(item.date))
                .replace("{time}", &format_time(item.date))
        });
        let parts: Vec<String> = count.into_iter().chain(date).collect();
        self.title.set_subtitle(&parts.join(" · "));
        self.save_action.set_enabled(item.can_save);
        let is_photo = item.media.kind == MediaKind::Photo;
        self.copy_action.set_enabled(item.can_save && is_photo);
    }

    fn locate(self: &Rc<Self>, chat_id: i64, message_id: i64, generation: u64) {
        let viewer = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(located) = fetch_located(chat_id, message_id).await else {
                return;
            };
            let sender = located.item.as_ref().and_then(|item| item.sender.clone());
            let name = match sender {
                Some(sender) => name_of(sender).await,
                None => String::new(),
            };
            let Some(viewer) = viewer.upgrade() else {
                return;
            };
            if viewer.generation.get() != generation {
                return;
            }
            viewer.title.set_title(&name);
            let shown = viewer.shown.borrow().clone();
            if let Some(mut item) = shown {
                if let Some(found) = &located.item {
                    (item.date, item.sender) = (found.date, found.sender.clone());
                    item.can_save = found.can_save;
                }
                viewer.apply(located, &item);
                viewer.shown.replace(Some(item));
            }
        });
    }

    fn apply(&self, located: Located, item: &Item) {
        let count = gettext("{position} of {total}")
            .replace("{position}", &located.position.to_string())
            .replace("{total}", &located.total.to_string());
        self.describe(item, (located.total > 1).then_some(count));
        self.set_neighbours(located.around);
    }

    fn set_neighbours(&self, around: Neighbours<Item>) {
        self.previous.set_visible(around.older.is_some());
        self.next.set_visible(around.newer.is_some());
        self.neighbours.replace(around);
    }

    /// Moves to the neighbour on one side, if there is one.
    fn go(self: &Rc<Self>, to_right: bool) {
        if self.is_closing.get() {
            return;
        }
        let target = {
            let around = self.neighbours.borrow();
            let side = if to_right {
                &around.newer
            } else {
                &around.older
            };
            side.clone()
        };
        let Some(item) = target else { return };
        if let Some(flying) = self.animation.take() {
            flying.skip();
        }
        let source = self.source_of(&item);
        let first = source.as_ref().and_then(picture_in);
        self.lift(source);
        self.show_item(
            item,
            first,
            if to_right {
                gtk::StackTransitionType::SlideLeft
            } else {
                gtk::StackTransitionType::SlideRight
            },
        );
    }

    fn load(
        self: &Rc<Self>,
        media: &Media,
        first: Option<gdk::Paintable>,
        transition: gtk::StackTransitionType,
    ) {
        self.watch.take();
        let file = downloads::latest(&media.file);
        let first = first.or_else(|| {
            let mini = media.mini.as_deref()?;
            media::mini_texture(mini, media.size, || {})
        });
        if media::media_state(&file) == MediaState::Open {
            self.loading.set_visible(false);
            self.show(media, Some(file.local.path), first, transition);
            return;
        }

        self.show(media, None, first.clone(), transition);
        self.loading.set_visible(true);
        self.progress.set_fraction(media::progress(&file));
        if media::media_state(&file) == MediaState::Download {
            downloads::download(&media.file);
        }
        let viewer = Rc::downgrade(self);
        let shown = media.clone();
        let is_shown = Cell::new(false);
        let watch = downloads::watch(&media.file, move |file| {
            let Some(viewer) = viewer.upgrade() else {
                return;
            };
            viewer.progress.set_fraction(media::progress(file));
            if file.local.is_downloading_completed && !is_shown.replace(true) {
                viewer.loading.set_visible(false);
                let path = Some(file.local.path.clone());
                viewer.show(
                    &shown,
                    path,
                    first.clone(),
                    gtk::StackTransitionType::Crossfade,
                );
            }
        });
        self.watch.replace(Some(watch));
    }

    /// Without a path there is only the small picture yet.
    fn show(
        self: &Rc<Self>,
        media: &Media,
        path: Option<String>,
        first: Option<gdk::Paintable>,
        transition: gtk::StackTransitionType,
    ) {
        let is_photo = media.kind == MediaKind::Photo;
        self.stop_film();
        let page: gtk::Widget = match path {
            Some(path) if !is_photo => {
                self.photo.take();
                self.video_page(media, &path, first.as_ref())
            }
            path => {
                let (room, window) = (self.room(), self.window_size());
                let photo = Photo::new(path, media.natural, room, window, first.as_ref());
                let page = photo.widget().clone().upcast();
                self.photo.replace(Some(photo));
                page
            }
        };
        self.zoom.set_visible(is_photo);
        let before = self.stack.visible_child();
        self.stack.add_child(&page);
        self.stack.set_transition_type(transition);
        self.stack.set_visible_child(&page);
        if let Some(before) = before {
            let stack = self.stack.downgrade();
            glib::timeout_add_local_once(
                std::time::Duration::from_millis(u64::from(FLIGHT_MS) * 2),
                move || {
                    if let Some(stack) = stack.upgrade()
                        && before.parent().as_ref() == Some(stack.upcast_ref())
                    {
                        stack.remove(&before);
                    }
                },
            );
        }
    }

    fn video_page(
        self: &Rc<Self>,
        media: &Media,
        path: &str,
        first: Option<&gdk::Paintable>,
    ) -> gtk::Widget {
        let start = self.start_at.take();
        let small = pip::take(media.file.id);
        if let (Some(film), Some(start)) = (&small, start) {
            film.seek(start);
            film.set_playing(true);
        }
        let film = small.or_else(|| {
            pip::hold(true);
            let (viewer, file) = (Rc::downgrade(self), path.to_owned());
            let is_looped = media.kind == MediaKind::Animation;
            let film = Film::open(media.file.id, path, is_looped, start, move || {
                if let Some(viewer) = viewer.upgrade() {
                    viewer.play_elsewhere(&file);
                }
            })?;
            film.set_playing(true);
            Some(film)
        });
        let Some(film) = film else {
            let (viewer, file) = (self.clone(), path.to_owned());
            glib::idle_add_local_once(move || viewer.play_elsewhere(&file));
            return gtk::Box::default().upcast();
        };
        let viewer = Rc::downgrade(self);
        let on_full = matches!(self.layer, Layer::Stage(_)).then(|| {
            let viewer = viewer.clone();
            let toggle: Rc<dyn Fn()> = Rc::new(move || {
                if let Some(viewer) = viewer.upgrade() {
                    viewer.toggle_full();
                }
            });
            toggle
        });
        let page = video::page(
            &film,
            first,
            move || {
                if let Some(viewer) = viewer.upgrade() {
                    viewer.shrink();
                }
            },
            on_full,
        );
        self.film.replace(Some(film));
        self.give_room(&page);
        page
    }

    fn give_room(&self, page: &gtk::Widget) {
        let room = self.room();
        page.set_margin_start(room.sides);
        page.set_margin_end(room.sides);
        page.set_margin_top(room.ends);
        page.set_margin_bottom(room.ends);
    }

    /// A video takes the whole screen, or gives it back.
    fn set_full(&self, is_full: bool) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let (Some(window), Layer::Stage(_)) = (window, &self.layer) else {
            return;
        };
        if self.is_full.replace(is_full) == is_full {
            return;
        }
        window.set_fullscreened(is_full);
        self.root.set_class_active("full", is_full);
        for part in &self.chrome {
            part.set_opacity(if is_full { 0.0 } else { 1.0 });
            part.set_can_target(!is_full);
        }
        // The caption never takes clicks.
        self.caption.set_can_target(false);
        if let Some(page) = self.stack.visible_child() {
            self.give_room(&page);
        }
    }

    fn toggle_full(&self) {
        if self.film.borrow().is_some() {
            self.set_full(!self.is_full.get());
        }
    }

    /// GStreamer can't play it (a missing codec): the default application may.
    fn play_elsewhere(self: &Rc<Self>, path: &str) {
        self.close();
        playback::open_file(&self.parent, path);
    }

    /// The video goes on in a small window.
    fn shrink(self: &Rc<Self>) {
        let (film, item) = (self.film.take(), self.shown.borrow().clone());
        if let (Some(film), Some(item)) = (film, item) {
            self.close();
            pip::present(film, self.gallery.clone(), item);
        }
    }

    fn stop_film(&self) {
        if let Some(film) = self.film.take() {
            film.set_playing(false);
        }
    }

    fn clear_pages(&self) {
        self.photo.take();
        self.stop_film();
        while let Some(page) = self.stack.first_child() {
            self.stack.remove(&page);
        }
    }

    fn turn(&self) {
        if let Some(photo) = &*self.photo.borrow() {
            photo.turn_left();
        }
    }

    fn step_zoom(&self, is_in: bool) {
        if let Some(photo) = &*self.photo.borrow() {
            photo.step(is_in);
        }
    }

    fn is_zoomed(&self) -> bool {
        self.photo.borrow().as_ref().is_some_and(Photo::is_zoomed)
    }

    fn add_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let viewer = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, keycode, state| {
            let Some(viewer) = viewer.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if viewer.more.is_active() {
                return glib::Propagation::Proceed;
            }
            let film = viewer.film.borrow().clone();
            // It has keys of its own.
            let focus = viewer.root.root().and_then(|root| root.focus());
            if focus.is_some_and(|it| it.ancestor(gtk::Popover::static_type()).is_some()) {
                return glib::Propagation::Proceed;
            }
            if state.contains(gdk::ModifierType::CONTROL_MASK) {
                match latin(key, keycode) {
                    gdk::Key::s if viewer.save_action.is_enabled() => viewer.save(),
                    gdk::Key::c if viewer.copy_action.is_enabled() => viewer.copy(),
                    gdk::Key::r => viewer.turn(),
                    _ => return glib::Propagation::Proceed,
                }
                return glib::Propagation::Stop;
            }
            match key {
                gdk::Key::Escape if viewer.is_full.get() => viewer.set_full(false),
                gdk::Key::Escape => viewer.close(),
                gdk::Key::F11 => viewer.toggle_full(),
                _ if film.is_some() && latin(key, keycode) == gdk::Key::f => viewer.toggle_full(),
                gdk::Key::space => match film {
                    Some(film) => film.toggle(),
                    None => viewer.close(),
                },
                gdk::Key::Left | gdk::Key::KP_Left => viewer.go(false),
                gdk::Key::Right | gdk::Key::KP_Right => viewer.go(true),
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => viewer.step_zoom(true),
                gdk::Key::minus | gdk::Key::KP_Subtract => viewer.step_zoom(false),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }

    /// A pull up or down lets go of the picture, one to a side goes to the next. With a finger,
    /// the mouse, or two fingers on the touchpad.
    fn add_pulling(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let viewer = Rc::downgrade(self);
        click.connect_released(move |_, _, x, y| {
            let Some(viewer) = viewer.upgrade() else {
                return;
            };
            let place = viewer.fitted_place();
            let (x, y) = (x as f32, y as f32);
            let is_beside = x < place.x
                || y < place.y
                || x > place.x + place.width
                || y > place.y + place.height;
            if is_beside
                && !viewer.is_full.get()
                && !viewer.is_zoomed()
                && viewer.pull.get() == Pull::None
            {
                viewer.close();
            }
        });
        self.stack.add_controller(click);

        let drag = gtk::GestureDrag::new();
        let viewer = Rc::downgrade(self);
        drag.connect_drag_begin(move |drag, _, _| {
            let can_pull = viewer.upgrade().is_some_and(|viewer| viewer.start_pull());
            if !can_pull {
                drag.set_state(gtk::EventSequenceState::Denied);
            }
        });
        let viewer = Rc::downgrade(self);
        drag.connect_drag_update(move |drag, x, y| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.pull_to(x, y);
                if viewer.pull.get() == Pull::Away {
                    drag.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        let viewer = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.end_pull();
            }
        });
        self.stack.add_controller(drag);

        let fingers = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        fingers.set_propagation_phase(gtk::PropagationPhase::Capture);
        let viewer = Rc::downgrade(self);
        fingers.connect_scroll_begin(move |_| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.start_pull();
            }
        });
        let viewer = Rc::downgrade(self);
        fingers.connect_scroll(move |fingers, dx, dy| {
            let has_ctrl = fingers
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let Some(viewer) = viewer.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if has_ctrl || viewer.is_zoomed() || fingers.unit() == gdk::ScrollUnit::Wheel {
                return glib::Propagation::Proceed;
            }
            let (x, y) = viewer.pulled.get();
            viewer.pull_to(x - dx, y - dy);
            glib::Propagation::Stop
        });
        let viewer = Rc::downgrade(self);
        fingers.connect_scroll_end(move |_| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.end_pull();
            }
        });
        self.stack.add_controller(fingers);
    }

    /// Videos have controls of their own to drag.
    fn start_pull(&self) -> bool {
        self.pulled.set((0.0, 0.0));
        let is_flying = self.flight.has_picture();
        let can_pull = self.photo.borrow().is_some() && !self.is_zoomed() && !is_flying;
        if can_pull && matches!(self.layer, Layer::Stage(_)) {
            self.pull.set(Pull::Undecided);
        }
        can_pull
    }

    fn pull_to(&self, x: f64, y: f64) {
        self.pulled.set((x, y));
        if self.pull.get() == Pull::Undecided && y.abs() > PULL_START && y.abs() > x.abs() {
            let picture = self.photo.borrow().as_ref().and_then(Photo::paintable);
            self.flight.set_picture(picture);
            self.stack.set_opacity(0.0);
            self.pull.set(Pull::Away);
        }
        if self.pull.get() == Pull::Away {
            let (_, height) = self.window_size();
            let away = (y.abs() / f64::from(height.max(1))).min(1.0) as f32;
            let place = Place {
                shade: 1.0 - away,
                ..self
                    .fitted_place()
                    .scaled(1.0 - away * 0.3)
                    .moved(x as f32, y as f32)
            };
            self.fade_chrome(1.0 - (away * 4.0).min(1.0));
            self.flight.move_to(place);
        }
    }

    fn end_pull(self: &Rc<Self>) {
        let (x, y) = self.pulled.get();
        match self.pull.replace(Pull::None) {
            Pull::None => {}
            Pull::Undecided if x.abs() > SWIPE_TO_NEXT => self.go(x < 0.0),
            Pull::Undecided => {}
            Pull::Away if y.abs() > PULL_TO_CLOSE => self.close(),
            Pull::Away => {
                let from = self.flight.place().unwrap_or(self.fitted_place());
                self.fly(from, self.fitted_place(), |viewer| viewer.land());
            }
        }
    }

    fn fill_more_menu(self: &Rc<Self>) {
        let popover = gtk::Popover::builder()
            .css_classes(["menu", "message-menu"])
            .has_arrow(false)
            .halign(gtk::Align::End)
            .build();
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["menu-card", "menu-items"])
            .build();
        popover.set_child(Some(&list));
        let actions = gio::SimpleActionGroup::new();
        let mut entries: Vec<(&str, String, &str, Run)> = vec![
            (
                COPY_ACTION,
                gettext("Copy Image"),
                "ggram-copy-symbolic",
                Self::copy,
            ),
            (
                SAVE_ACTION,
                gettext("Save As…"),
                "ggram-download-symbolic",
                Self::save,
            ),
        ];
        if let Gallery::Chat(_) = self.gallery {
            entries.push((
                "show",
                gettext("Show Message"),
                "ggram-chats-symbolic",
                Self::show_message,
            ));
        }
        if matches!(&self.gallery, Gallery::Photos(photos) if photos.is_mine) {
            entries.push((
                "delete",
                gettext("Delete"),
                "ggram-delete-symbolic",
                Self::ask_delete,
            ));
        }
        for (name, label, icon, run) in entries {
            let action = match name {
                SAVE_ACTION => self.save_action.clone(),
                COPY_ACTION => self.copy_action.clone(),
                _ => gio::SimpleAction::new(name, None),
            };
            let viewer = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(viewer) = viewer.upgrade() {
                    run(&viewer);
                }
            });
            actions.add_action(&action);
            let action = format!("viewer.{name}");
            let button = menu_button(&popover, &label, Some(icon), &action, None);
            list.append(&button);
        }
        self.root.insert_action_group("viewer", Some(&actions));
        self.more.set_popover(Some(&popover));
    }

    fn copy(self: &Rc<Self>) {
        let Some(item) = self.shown.borrow().clone() else {
            return;
        };
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let (priority, id) = (tdlib::PRIORITY_USER, tdlib::client_id());
            let request = functions::download_file(item.media.file.id, priority, 0, 0, true, id);
            let enums::File::File(file) = match call(request).await {
                Ok(file) => file,
                Err(error) => return viewer.show_error(&error),
            };
            match gdk::Texture::from_filename(&file.local.path) {
                Ok(texture) => {
                    viewer.root.clipboard().set_texture(&texture);
                    viewer.toast(&gettext("Image copied"));
                }
                Err(error) => viewer.toast(error.message()),
            }
        });
    }

    fn save(self: &Rc<Self>) {
        let Some(item) = self.shown.borrow().clone() else {
            return;
        };
        let viewer = Rc::downgrade(self);
        save::save_as(&self.root, &item.media, item.date, move |notice| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.toast(&notice);
            }
        });
    }

    fn show_message(self: &Rc<Self>) {
        let id = self.shown.borrow().as_ref().map(|item| item.id);
        let (Gallery::Chat(chat_id), Some(id)) = (&self.gallery, id) else {
            return;
        };
        let target = (*chat_id, id).to_variant();
        if self
            .parent
            .activate_action(SHOW_MESSAGE_ACTION, Some(&target))
            .is_ok()
        {
            self.leave();
        }
    }

    fn ask_delete(self: &Rc<Self>) {
        let viewer = Rc::downgrade(self);
        confirm(
            &self.root,
            &gettext("Delete this photo?"),
            "",
            &gettext("Delete"),
            move || {
                if let Some(viewer) = viewer.upgrade() {
                    viewer.delete();
                }
            },
        );
    }

    fn delete(self: &Rc<Self>) {
        let Some(id) = self.shown.borrow().as_ref().map(|item| item.id) else {
            return;
        };
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            match call(functions::delete_profile_photo(id, tdlib::client_id())).await {
                Ok(()) => viewer.drop_photo(id),
                Err(error) => viewer.show_error(&error),
            }
        });
    }

    /// Shows the photo that takes the place of the deleted one.
    fn drop_photo(self: &Rc<Self>, id: i64) {
        let Gallery::Photos(photos) = &self.gallery else {
            return;
        };
        let next = {
            let mut items = photos.items.borrow_mut();
            let Some(index) = items.iter().position(|item| item.id == id) else {
                return;
            };
            items.remove(index);
            items.get(index).or(items.last()).cloned()
        };
        match next {
            Some(item) => self.show_item(item, None, gtk::StackTransitionType::Crossfade),
            None => self.close(),
        }
    }

    /// Telegram adds the photo again as the newest one, under an id that isn't known here.
    fn make_main(self: &Rc<Self>) {
        let Some(id) = self.shown.borrow().as_ref().map(|item| item.id) else {
            return;
        };
        let viewer = self.clone();
        let photo = InputChatPhoto::Previous(InputChatPhotoPrevious { chat_photo_id: id });
        self.set_main.set_sensitive(false);
        glib::spawn_future_local(async move {
            let set = functions::set_profile_photo(photo, false, tdlib::client_id());
            let set = call(set).await;
            viewer.set_main.set_sensitive(true);
            match set {
                Ok(()) => viewer.close(),
                Err(error) => viewer.show_error(&error),
            }
        });
    }

    fn show_error(&self, error: &TdError) {
        self.toast(&error.to_string());
    }

    fn toast(&self, text: &str) {
        self.toasts
            .add_toast(adw::Toast::new(&glib::markup_escape_text(text)));
    }
}

fn side_button(icon: &str, label: &str) -> gtk::Button {
    let button = icon_button(icon, label);
    button.set_css_classes(&["circular", "viewer-side"]);
    button.set_valign(gtk::Align::Center);
    button.set_visible(false);
    button
}

fn find(widget: &gtk::Widget, is_it: &dyn Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    if !widget.is_mapped() {
        return None;
    }
    if is_it(widget) {
        return Some(widget.clone());
    }
    std::iter::successors(widget.first_child(), |child| child.next_sibling())
        .find_map(|child| find(&child, is_it))
}

/// The picture that a widget shows, as it is now.
fn picture_in(widget: &gtk::Widget) -> Option<gdk::Paintable> {
    let picture = widget.downcast_ref::<gtk::Picture>();
    let avatar = widget.downcast_ref::<adw::Avatar>();
    let shown = picture
        .and_then(gtk::Picture::paintable)
        .or_else(|| avatar.and_then(adw::Avatar::custom_image))?;
    Some(shown.current_image())
}

async fn name_of(sender: MessageSender) -> String {
    let client_id = tdlib::client_id();
    match sender {
        MessageSender::User(user) => match functions::get_user(user.user_id, client_id).await {
            Ok(User::User(user)) => format!("{} {}", user.first_name, user.last_name)
                .trim()
                .to_owned(),
            Err(_) => String::new(),
        },
        MessageSender::Chat(chat) => match functions::get_chat(chat.chat_id, client_id).await {
            Ok(Chat::Chat(chat)) => chat.title,
            Err(_) => String::new(),
        },
    }
}
