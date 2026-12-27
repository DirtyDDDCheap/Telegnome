//! What lies behind the messages: colors, a drawing over them, or a picture.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use tdlib_rs::enums::BackgroundType;
use tdlib_rs::types::{Background, Document, File};

use super::pattern::{self, Ink};
use super::{fill, picture};
use crate::features::media::downloads::download_now;

/// A background, and how much black goes over it in percent.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub background: Background,
    pub dimming: i32,
}

#[derive(Clone)]
pub struct Backdrop(Rc<Parts>);

struct Parts {
    root: gtk::Overlay,
    fill: gtk::Picture,
    /// The drawing over the colors, or the picture.
    image: gtk::Picture,
    shade: gtk::Box,
    drawing: RefCell<Option<gdk::Texture>>,
    size: Cell<(i32, i32)>,
    /// A tile in a list, for which the small pictures do.
    is_small: bool,
    look: RefCell<Option<Look>>,
}

fn layer(fit: gtk::ContentFit) -> gtk::Picture {
    gtk::Picture::builder()
        .content_fit(fit)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
        .build()
}

impl Backdrop {
    pub fn new() -> Self {
        Self::sized(false)
    }

    pub fn small() -> Self {
        Self::sized(true)
    }

    fn sized(is_small: bool) -> Self {
        let fill = layer(gtk::ContentFit::Fill);
        let image = layer(gtk::ContentFit::Cover);
        let shade = gtk::Box::builder()
            .css_classes(["backdrop-shade"])
            .visible(false)
            .build();
        // The only widget that tells its size.
        let ruler = gtk::DrawingArea::new();
        let root = gtk::Overlay::builder()
            .child(&fill)
            .can_target(false)
            .visible(false)
            .build();
        root.add_overlay(&image);
        root.add_overlay(&shade);
        root.add_overlay(&ruler);
        let backdrop = Self(Rc::new(Parts {
            root,
            fill,
            image,
            shade,
            drawing: RefCell::default(),
            size: Cell::default(),
            is_small,
            look: RefCell::default(),
        }));
        let parts = Rc::downgrade(&backdrop.0);
        ruler.connect_resize(move |_, width, height| {
            let Some(parts) = parts.upgrade() else {
                return;
            };
            parts.size.set((width, height));
            // Not while the sizes are being given out.
            glib::idle_add_local_once(move || parts.lay_drawing());
        });
        backdrop
    }

    pub fn widget(&self) -> &gtk::Overlay {
        &self.0.root
    }

    /// `None` leaves the place to the app's own wallpaper.
    pub fn show(&self, look: Option<Look>) {
        let parts = &self.0;
        if *parts.look.borrow() == look {
            return;
        }
        let before = parts.look.replace(look.clone());
        parts.fill.set_paintable(gdk::Paintable::NONE);
        // The same drawing with other colors stays until it is made anew.
        if !has_same_drawing(before.as_ref(), look.as_ref()) {
            parts.drawing.replace(None);
            parts.image.set_paintable(gdk::Paintable::NONE);
        }
        parts.root.set_visible(look.is_some());
        let Some(look) = look else {
            return;
        };
        parts.shade.set_visible(look.dimming > 0);
        parts
            .shade
            .set_opacity(f64::from(look.dimming.clamp(0, 100)) / 100.0);
        match look.background.r#type.clone() {
            BackgroundType::Fill(plain) => {
                parts.fill.set_paintable(Some(&fill::texture(&plain.fill)));
            }
            BackgroundType::Pattern(drawn) => {
                parts.fill.set_paintable(Some(&fill::texture(&drawn.fill)));
                let (ink, is_small) = (Ink::of(&drawn), parts.is_small);
                self.load(look, move |document| async move {
                    pattern::load(path_of(&document.document).await?, ink, is_small).await
                });
            }
            BackgroundType::Wallpaper(wallpaper) => {
                self.show_miniature(&look);
                let is_small = parts.is_small;
                self.load(look, move |document| async move {
                    let small = document.thumbnail.filter(|_| is_small);
                    let file = small.map_or(document.document, |small| small.file);
                    let path = path_of(&file).await?;
                    picture::load(path, wallpaper.is_blurred).await
                });
            }
            BackgroundType::ChatTheme(_) => {}
        }
    }

    fn show_miniature(&self, look: &Look) {
        let document = look.background.document.as_ref();
        let Some(small) = document.and_then(|document| document.minithumbnail.clone()) else {
            return;
        };
        let (backdrop, look) = (self.clone(), look.clone());
        relm4::spawn_local(async move {
            let texture = picture::miniature(small.data).await;
            let parts = &backdrop.0;
            if parts.shows(&look) && parts.image.paintable().is_none() {
                parts.image.set_paintable(texture.as_ref());
            }
        });
    }

    fn load<F: Future<Output = Option<gdk::Texture>> + 'static>(
        &self,
        look: Look,
        load: impl FnOnce(Document) -> F,
    ) {
        let Some(document) = look.background.document.clone() else {
            return;
        };
        let (texture, backdrop) = (load(document), self.clone());
        relm4::spawn_local(async move {
            let texture = texture.await;
            let parts = &backdrop.0;
            if !parts.shows(&look) {
                return;
            }
            let Some(texture) = texture else { return };
            if let BackgroundType::Pattern(_) = look.background.r#type {
                parts.drawing.replace(Some(texture));
                parts.lay_drawing();
            } else {
                parts.image.set_paintable(Some(&texture));
            }
        });
    }
}

fn has_same_drawing(before: Option<&Look>, now: Option<&Look>) -> bool {
    let drawing = |look: &Look| match look.background.r#type {
        BackgroundType::Pattern(_) => Some(look.background.id),
        _ => None,
    };
    let before = before.and_then(drawing);
    before.is_some() && before == now.and_then(drawing)
}

impl Parts {
    fn shows(&self, look: &Look) -> bool {
        self.look.borrow().as_ref() == Some(look)
    }

    fn lay_drawing(&self) {
        if let Some(drawing) = &*self.drawing.borrow() {
            let tiled = pattern::tiled(drawing, self.size.get());
            self.image.set_paintable(tiled.as_ref());
        }
    }
}

async fn path_of(file: &File) -> Option<String> {
    if file.local.is_downloading_completed {
        return Some(file.local.path.clone());
    }
    download_now(file.id).await
}
