use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::enums::{Count, FoundChatMessages, InputChatPhoto, SearchMessagesFilter};
use tdlib_rs::functions;
use tdlib_rs::types::{InputChatPhotoPrevious, Message};

use super::downloads::{self, Watch};
use super::photos::Photos;
use super::playback::open_stream;
use super::{self as media, Media, MediaKind, MediaState};
use crate::components::widgets::confirm;
use crate::features::player;
use crate::libs::tdlib::{self, TdError, call};
use crate::modules::message_body::MessageBody;

const WINDOW_MARGIN: i32 = 48;
const MIN_CONTENT: i32 = 320;
/// Photos and videos fetched on each side of the viewed one to find its neighbours.
const NEIGHBOUR_WINDOW: i32 = 5;
const ITEM_PAGE: &str = "item";

/// Opens a photo or video of `chat_id` full size, with the chat's other photos and videos
/// as the gallery. A file that isn't local yet downloads with the user's priority while
/// the dialog shows its progress.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    message_id: i64,
    media: &Media,
    caption: &str,
) {
    let item = Item {
        id: message_id,
        media: media.clone(),
        caption: caption.to_owned(),
    };
    open(parent, Gallery::Chat(chat_id), item);
}

/// Shows a photo or video that isn't a message's, among the others of the same page.
pub fn present_page(parent: &impl IsA<gtk::Widget>, media: Vec<Media>, index: usize) {
    let items: Vec<Item> = media
        .into_iter()
        .zip(1..)
        .map(|(media, id)| Item {
            id,
            media,
            caption: String::new(),
        })
        .collect();
    let Some(shown) = items.get(index).cloned() else {
        return;
    };
    open(parent, Gallery::Page(items), shown);
}

pub(super) fn open(parent: &impl IsA<gtk::Widget>, gallery: Gallery, item: Item) {
    let window = parent.root().and_downcast::<gtk::Window>();
    let (width, height) = window
        .as_ref()
        .map_or((800, 600), |w| (w.width(), w.height()));
    let content = (
        (width - WINDOW_MARGIN).max(MIN_CONTENT),
        (height - WINDOW_MARGIN).max(MIN_CONTENT),
    );

    let stack = gtk::Stack::new();
    stack.add_css_class("osd");
    stack.set_vexpand(true);
    let spinner_page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    spinner_page.append(&adw::Spinner::new());
    let progress = gtk::ProgressBar::builder().width_request(200).build();
    spinner_page.append(&progress);
    stack.add_named(&spinner_page, Some("loading"));

    let counter = gtk::Label::new(None);
    counter.add_css_class("heading");
    counter.add_css_class("numeric");
    let previous = nav_button("ggram-back-symbolic", &gettext("Previous"));
    let next = nav_button("ggram-forward-arrow-symbolic", &gettext("Next"));
    let header = adw::HeaderBar::new();
    header.pack_start(&previous);
    header.pack_start(&next);
    header.set_title_widget(Some(&counter));
    let delete = nav_button("ggram-delete-symbolic", &gettext("Delete"));
    let set_main = gtk::Button::builder()
        .label(gettext("Set as Main Photo"))
        .css_classes(["flat"])
        .visible(false)
        .build();
    if matches!(&gallery, Gallery::Photos(photos) if photos.is_mine) {
        delete.set_sensitive(true);
        header.pack_end(&delete);
        header.pack_end(&set_main);
    }

    let caption_label = gtk::Label::builder()
        .wrap(true)
        .justify(gtk::Justification::Center)
        .margin_top(8)
        .margin_bottom(12)
        .margin_start(16)
        .margin_end(16)
        .visible(false)
        .build();
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.append(&stack);
    page.append(&caption_label);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    toolbar.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(if item.media.title.is_empty() {
            gettext("Media")
        } else {
            item.media.title.clone()
        })
        .content_width(content.0)
        .content_height(content.1)
        .child(&toolbar)
        .build();

    let viewer = Viewer {
        stack,
        progress,
        dialog: dialog.clone(),
        parent: parent.clone().upcast(),
        content,
        gallery,
        shown_id: Rc::default(),
        toasts,
        set_main,
        counter,
        previous,
        next,
        caption: caption_label,
        neighbours: Rc::new(RefCell::new(Neighbours {
            older: None,
            newer: None,
        })),
        generation: Rc::default(),
        watch: Rc::default(),
    };

    let older = viewer.clone();
    viewer
        .previous
        .connect_clicked(move |_| older.go(|n| &n.older));
    let newer = viewer.clone();
    viewer.next.connect_clicked(move |_| newer.go(|n| &n.newer));
    let main = viewer.clone();
    viewer.set_main.connect_clicked(move |_| main.make_main());
    let deleting = viewer.clone();
    delete.connect_clicked(move |button| {
        let viewer = deleting.clone();
        confirm(
            button,
            &gettext("Delete this photo?"),
            "",
            &gettext("Delete"),
            move || viewer.delete(),
        );
    });
    let keys = gtk::EventControllerKey::new();
    let arrows = viewer.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        match key {
            gdk::Key::Left => arrows.go(|n| &n.older),
            gdk::Key::Right => arrows.go(|n| &n.newer),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    toolbar.add_controller(keys);

    // The watch (and with it the download interest) ends with the dialog.
    let closing = viewer.clone();
    dialog.connect_closed(move |_| {
        closing.watch.take();
        closing.clear_page();
    });
    viewer.show_item(item);
    dialog.present(Some(parent));
}

fn nav_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button.add_css_class("flat");
    button.set_sensitive(false);
    button
}

/// Where the viewed item's neighbours come from.
#[derive(Clone)]
pub(super) enum Gallery {
    /// The photos and videos in a chat.
    Chat(i64),
    /// Profile photos: the older ones are on the right.
    Photos(Photos),
    /// What a web page shows, from its start: the later ones are on the right.
    Page(Vec<Item>),
}

/// A photo or video, as the gallery shows it.
#[derive(Clone)]
pub(super) struct Item {
    /// Of the message, or of the profile photo.
    pub id: i64,
    pub media: Media,
    pub caption: String,
}

/// The nearest items on the left and right of the viewed one: in a chat, the older and the
/// newer message.
struct Neighbours<T> {
    older: Option<T>,
    newer: Option<T>,
}

struct Located {
    position: i32,
    total: i32,
    around: Neighbours<Item>,
}

#[derive(Clone)]
struct Viewer {
    stack: gtk::Stack,
    progress: gtk::ProgressBar,
    dialog: adw::Dialog,
    parent: gtk::Widget,
    content: (i32, i32),
    gallery: Gallery,
    shown_id: Rc<Cell<i64>>,
    toasts: adw::ToastOverlay,
    /// For the user's own earlier photos.
    set_main: gtk::Button,
    counter: gtk::Label,
    previous: gtk::Button,
    next: gtk::Button,
    caption: gtk::Label,
    neighbours: Rc<RefCell<Neighbours<Item>>>,
    /// Bumped by every item shown, so a late answer for an earlier item is ignored.
    generation: Rc<Cell<u64>>,
    watch: Rc<RefCell<Option<Watch>>>,
}

impl Viewer {
    fn show_item(&self, item: Item) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.set_neighbours(Neighbours {
            older: None,
            newer: None,
        });
        self.counter.set_label("");
        self.caption.set_label(&item.caption);
        self.caption.set_visible(!item.caption.is_empty());

        self.load(&item.media);
        self.shown_id.set(item.id);
        match &self.gallery {
            Gallery::Chat(chat_id) => self.locate(*chat_id, item.id, generation),
            Gallery::Photos(photos) => {
                if let Some(located) = locate_photo(&photos.items.borrow(), item.id) {
                    self.set_main
                        .set_visible(photos.is_mine && located.position > 1);
                    self.apply(located);
                }
            }
            Gallery::Page(items) => {
                if let Some(located) = locate_photo(items, item.id) {
                    self.apply(located);
                }
            }
        }
    }

    /// Moves to the neighbour on one side, if there is one.
    fn go(&self, side: fn(&Neighbours<Item>) -> &Option<Item>) {
        let target = side(&self.neighbours.borrow()).clone();
        if let Some(item) = target {
            self.show_item(item);
        }
    }

    fn locate(&self, chat_id: i64, message_id: i64, generation: u64) {
        let viewer = self.clone();
        glib::spawn_future_local(async move {
            let Some(located) = fetch_located(chat_id, message_id).await else {
                return;
            };
            if viewer.generation.get() == generation {
                viewer.apply(located);
            }
        });
    }

    fn apply(&self, located: Located) {
        self.counter.set_label(
            &gettext("{position} of {total}")
                .replace("{position}", &located.position.to_string())
                .replace("{total}", &located.total.to_string()),
        );
        self.set_neighbours(located.around);
    }

    fn delete(&self) {
        let (viewer, id) = (self.clone(), self.shown_id.get());
        glib::spawn_future_local(async move {
            match call(functions::delete_profile_photo(id, tdlib::client_id())).await {
                Ok(()) => viewer.drop_photo(id),
                Err(error) => viewer.show_error(&error),
            }
        });
    }

    /// Shows the photo that takes the place of the deleted one.
    fn drop_photo(&self, id: i64) {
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
            Some(item) => self.show_item(item),
            None => {
                self.dialog.close();
            }
        }
    }

    /// Telegram adds the photo again as the newest one, under an id that isn't known here.
    fn make_main(&self) {
        let viewer = self.clone();
        let photo = InputChatPhoto::Previous(InputChatPhotoPrevious {
            chat_photo_id: self.shown_id.get(),
        });
        self.set_main.set_sensitive(false);
        glib::spawn_future_local(async move {
            let set = functions::set_profile_photo(photo, false, tdlib::client_id());
            let set = call(set).await;
            viewer.set_main.set_sensitive(true);
            match set {
                Ok(()) => {
                    viewer.dialog.close();
                }
                Err(error) => viewer.show_error(&error),
            }
        });
    }

    fn show_error(&self, error: &TdError) {
        self.toasts
            .add_toast(adw::Toast::new(&glib::markup_escape_text(
                &error.to_string(),
            )));
    }

    fn set_neighbours(&self, around: Neighbours<Item>) {
        self.previous.set_sensitive(around.older.is_some());
        self.next.set_sensitive(around.newer.is_some());
        self.neighbours.replace(around);
    }

    fn load(&self, media: &Media) {
        self.watch.take();
        self.clear_page();
        let file = downloads::latest(&media.file);
        if media::media_state(&file) == MediaState::Open {
            self.show(media, &file.local.path);
            return;
        }

        self.stack.set_visible_child_name("loading");
        if media::media_state(&file) == MediaState::Download {
            downloads::download(&media.file);
        }
        let viewer = self.clone();
        let shown = media.clone();
        let is_shown = Cell::new(false);
        let watch = downloads::watch(&media.file, move |file| {
            viewer.progress.set_fraction(media::progress(file));
            if file.local.is_downloading_completed && !is_shown.replace(true) {
                viewer.show(&shown, &file.local.path);
            }
        });
        self.watch.replace(Some(watch));
    }

    fn show(&self, media: &Media, path: &str) {
        self.clear_page();
        match media.kind {
            MediaKind::Photo => self.show_photo(path),
            kind => self.show_video(path, kind == MediaKind::Animation),
        }
    }

    fn clear_page(&self) {
        let Some(page) = self.stack.child_by_name(ITEM_PAGE) else {
            return;
        };
        if let Some(video) = page.downcast_ref::<gtk::Video>() {
            video.set_media_stream(None::<&gtk::MediaStream>);
        }
        self.stack.remove(&page);
    }

    /// The photo fits the window, decoded to that size on a worker thread. A double click
    /// switches to its real size and back.
    fn show_photo(&self, path: &str) {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .build();
        let scrolled = gtk::ScrolledWindow::builder().child(&picture).build();
        self.stack.add_named(&scrolled, Some(ITEM_PAGE));
        self.stack.set_visible_child_name(ITEM_PAGE);

        let (path, max) = (path.to_owned(), self.content);
        let fitted = picture.clone();
        let fit_path = path.clone();
        glib::spawn_future_local(async move {
            if let Some(texture) = media::decode_fit(fit_path, max).await {
                fitted.set_paintable(Some(&texture));
            }
        });

        let is_actual_size = Rc::new(Cell::new(false));
        let click = gtk::GestureClick::new();
        click.connect_pressed(move |gesture, presses, _, _| {
            if presses != 2 {
                return;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);

            let is_actual = !is_actual_size.get();
            is_actual_size.set(is_actual);
            picture.set_can_shrink(!is_actual);
            picture.set_content_fit(if is_actual {
                gtk::ContentFit::ScaleDown
            } else {
                gtk::ContentFit::Contain
            });
            let (picture, path) = (picture.clone(), path.clone());
            glib::spawn_future_local(async move {
                let texture = if is_actual {
                    gio::spawn_blocking(move || gdk::Texture::from_filename(path).ok())
                        .await
                        .ok()
                        .flatten()
                } else {
                    media::decode_fit(path, max).await
                };
                if let Some(texture) = texture {
                    picture.set_paintable(Some(&texture));
                }
            });
        });
        scrolled.add_controller(click);
    }

    fn show_video(&self, path: &str, is_looped: bool) {
        let viewer = self.clone();
        let stream = open_stream(path, &self.parent, move || {
            viewer.dialog.close();
        });
        stream.set_loop(is_looped);
        // A GIF makes no sound of its own.
        if !is_looped {
            stream.connect_playing_notify(|stream| {
                if stream.is_playing() {
                    player::pause();
                }
            });
        }
        let video = gtk::Video::builder()
            .media_stream(&stream)
            .autoplay(true)
            .build();
        self.stack.add_named(&video, Some(ITEM_PAGE));
        self.stack.set_visible_child_name(ITEM_PAGE);
    }
}

fn locate_photo(items: &[Item], id: i64) -> Option<Located> {
    let index = items.iter().position(|item| item.id == id)?;
    let left = index.checked_sub(1).and_then(|index| items.get(index));
    Some(Located {
        position: index as i32 + 1,
        total: items.len() as i32,
        around: Neighbours {
            older: left.cloned(),
            newer: items.get(index + 1).cloned(),
        },
    })
}

/// The viewed item's place among the chat's photos and videos, and its neighbours.
async fn fetch_located(chat_id: i64, message_id: i64) -> Option<Located> {
    let client_id = tdlib::client_id();
    let Count::Count(position) = functions::get_chat_message_position(
        chat_id,
        None,
        SearchMessagesFilter::PhotoAndVideo,
        message_id,
        client_id,
    )
    .await
    .ok()?;
    let FoundChatMessages::FoundChatMessages(found) = functions::search_chat_messages(
        chat_id,
        None,
        String::new(),
        None,
        message_id,
        -NEIGHBOUR_WINDOW,
        2 * NEIGHBOUR_WINDOW + 1,
        Some(SearchMessagesFilter::PhotoAndVideo),
        client_id,
    )
    .await
    .ok()?;

    let items = found
        .messages
        .iter()
        .filter_map(|message| Some((message.id, item_of(message)?)))
        .collect();
    Some(Located {
        position: position.count,
        total: found.total_count,
        around: neighbours(items, message_id),
    })
}

fn item_of(message: &Message) -> Option<Item> {
    Some(Item {
        id: message.id,
        media: media::media_of(&message.content)?,
        caption: MessageBody::of(&message.content)
            .caption()
            .map_or_else(String::new, |caption| caption.text.clone()),
    })
}

/// The items nearest to `message_id` on each side. `items` are (message id, item) pairs in
/// any order; the viewed message itself is not a neighbour.
fn neighbours<T>(mut items: Vec<(i64, T)>, message_id: i64) -> Neighbours<T> {
    items.retain(|(id, _)| *id != message_id);
    items.sort_by_key(|(id, _)| *id);
    let newer_start = items.partition_point(|(id, _)| *id < message_id);
    let newer = items.split_off(newer_start);
    Neighbours {
        older: items.pop().map(|(_, item)| item),
        newer: newer.into_iter().next().map(|(_, item)| item),
    }
}
