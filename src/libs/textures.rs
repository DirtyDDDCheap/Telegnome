use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::ops::Range;
use std::pin::Pin;
use std::rc::Rc;

use relm4::gtk::gdk_pixbuf::{InterpType, Pixbuf};
use relm4::gtk::{self, gdk, gio, glib, graphene, gsk, prelude::*};

use super::turns::Turn;

type Soon<T> = Pin<Box<dyn Future<Output = Option<T>>>>;

struct Request {
    /// `None` for what loads at once.
    turn: Option<Soon<Rc<Turn>>>,
    decode: Soon<gdk::Texture>,
    on_ready: Box<dyn FnOnce()>,
}

/// Textures by key, least recently used dropped first once over the byte budget. Cloning
/// shares the cache.
pub struct TextureCache<K>(Rc<State<K>>);

struct State<K> {
    textures: RefCell<Lru<K, gdk::Texture>>,
    /// Textures over the budget that a widget still shows: a rebound row must find its own.
    shown: RefCell<HashMap<K, glib::WeakRef<gdk::Texture>>>,
    loading: RefCell<HashMap<K, Vec<Request>>>,
}

impl<K> Clone for TextureCache<K> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K: Hash + Eq + Clone + 'static> TextureCache<K> {
    pub fn new(limit_bytes: usize) -> Self {
        Self(Rc::new(State {
            textures: RefCell::new(Lru::new(limit_bytes)),
            shown: RefCell::default(),
            loading: RefCell::default(),
        }))
    }

    pub fn get(&self, key: &K) -> Option<gdk::Texture> {
        let cached = self.0.textures.borrow_mut().get(key);
        cached.or_else(|| self.0.shown.borrow().get(key)?.upgrade())
    }

    /// One load per key: of all callers, the first that gets its `turn` runs its `decode`.
    /// The `on_ready` of each runs once the texture is cached, unless the decode failed.
    pub fn load(
        &self,
        key: K,
        turn: Option<impl Future<Output = Option<Rc<Turn>>> + 'static>,
        decode: impl Future<Output = Option<gdk::Texture>> + 'static,
        on_ready: impl FnOnce() + 'static,
    ) {
        let is_first = {
            let mut loading = self.0.loading.borrow_mut();
            let requests = loading.entry(key.clone()).or_default();
            requests.push(Request {
                turn: turn.map(|turn| Box::pin(turn) as Soon<Rc<Turn>>),
                decode: Box::pin(decode),
                on_ready: Box::new(on_ready),
            });
            requests.len() == 1
        };
        if !is_first {
            return;
        }

        let state = self.0.clone();
        relm4::spawn_local(async move {
            let texture = state.next_texture(&key).await;
            let requests = state.loading.borrow_mut().remove(&key).unwrap_or_default();
            let Some(texture) = texture else {
                return;
            };

            let bytes = texture_bytes((texture.width(), texture.height()));
            let mut shown = state.shown.borrow_mut();
            shown.retain(|_, texture| texture.upgrade().is_some());
            shown.insert(key.clone(), texture.downgrade());
            drop(shown);
            state.textures.borrow_mut().insert(key, texture, bytes);
            requests.into_iter().for_each(|it| (it.on_ready)());
        });
    }

    pub fn clear(&self) {
        self.0.textures.borrow_mut().clear();
        self.0.shown.borrow_mut().clear();
        self.0.loading.borrow_mut().clear();
    }
}

impl<K: Hash + Eq> State<K> {
    /// A row that goes on to another picture gives up its turn, but others may wait for this
    /// one.
    async fn next_texture(&self, key: &K) -> Option<gdk::Texture> {
        for index in 0.. {
            let _turn = match self.request(key, index, |it| it.turn.take())? {
                Some(turn) => match turn.await {
                    Some(turn) => Some(turn),
                    None => continue,
                },
                None => None,
            };
            let take = |it: &mut Request| {
                std::mem::replace(&mut it.decode, Box::pin(std::future::ready(None)))
            };
            return self.request(key, index, take)?.await;
        }
        None
    }

    fn request<T>(&self, key: &K, index: usize, f: impl FnOnce(&mut Request) -> T) -> Option<T> {
        let mut loading = self.loading.borrow_mut();
        Some(f(loading.get_mut(key)?.get_mut(index)?))
    }
}

fn texture_bytes(size: (i32, i32)) -> usize {
    usize::try_from(size.0).unwrap_or_default() * usize::try_from(size.1).unwrap_or_default() * 4
}

struct Lru<K, V> {
    entries: HashMap<K, LruEntry<V>>,
    bytes: usize,
    limit: usize,
    tick: u64,
}

struct LruEntry<V> {
    value: V,
    bytes: usize,
    used: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> Lru<K, V> {
    fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            limit,
            tick: 0,
        }
    }

    fn get(&mut self, key: &K) -> Option<V> {
        self.tick += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.tick;
        Some(entry.value.clone())
    }

    fn insert(&mut self, key: K, value: V, bytes: usize) {
        self.tick += 1;
        let entry = LruEntry {
            value,
            bytes,
            used: self.tick,
        };
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;

        // The newest entry stays even when it alone is over the budget.
        while self.bytes > self.limit && self.entries.len() > 1 {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
            else {
                return;
            };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes -= old.bytes;
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}

/// Largest factor of the target a scaled side may reach: a 1×10000 strip must not allocate a
/// gigapixel pixbuf.
const MAX_COVER_STRETCH: i32 = 20;

pub fn cover_rect(src: (i32, i32), dst: (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let (sw, sh) = (f64::from(src.0.max(1)), f64::from(src.1.max(1)));
    let scale = (f64::from(dst.0) / sw).max(f64::from(dst.1) / sh);
    let stretch = |side: f64, target: i32| {
        ((side * scale).ceil() as i32).clamp(target, target.saturating_mul(MAX_COVER_STRETCH))
    };
    let scaled = (stretch(sw, dst.0), stretch(sh, dst.1));
    (scaled, ((scaled.0 - dst.0) / 2, (scaled.1 - dst.1) / 2))
}

thread_local! {
    static PIXEL_RATIO: Cell<f64> = const { Cell::new(1.0) };
}

/// Pixels per logical pixel on the sharpest screen: a window can move there at any time.
pub fn pixel_ratio() -> f64 {
    PIXEL_RATIO.get()
}

/// Keeps [`pixel_ratio`] right while screens come, go and change.
pub fn follow_screens(display: &gdk::Display) {
    let screens = display.monitors();
    screens.connect_items_changed(|screens, position, _, added| {
        watch_screens(screens, position..position + added);
    });
    watch_screens(&screens, 0..screens.n_items());
}

fn watch_screens(screens: &gio::ListModel, new: Range<u32>) {
    let screen_at = |index| screens.item(index).and_downcast::<gdk::Monitor>();
    for screen in new.filter_map(screen_at) {
        let all = screens.downgrade();
        screen.connect_scale_notify(move |_| {
            if let Some(all) = all.upgrade() {
                measure_screens(&all);
            }
        });
    }
    measure_screens(screens);
}

fn measure_screens(screens: &gio::ListModel) {
    let screens = screens.iter::<gdk::Monitor>().flatten();
    PIXEL_RATIO.set(screens.map(|screen| screen.scale()).fold(1.0, f64::max));
}

/// Shows a texture at `size`, whatever number of pixels it has.
pub fn at_size(texture: &gdk::Texture, size: (i32, i32)) -> Option<gdk::Paintable> {
    if (texture.width(), texture.height()) == size {
        return Some(texture.clone().upcast());
    }
    let (width, height) = (size.0 as f32, size.1 as f32);
    let snapshot = gtk::Snapshot::new();
    let place = graphene::Rect::new(0.0, 0.0, width, height);
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Linear, &place);
    snapshot.to_paintable(Some(&graphene::Size::new(width, height)))
}

/// `size` with up to `ratio` times the pixels, but not more than the picture has.
fn pixels_for(source: (i32, i32), size: (i32, i32), ratio: f64) -> (i32, i32) {
    let side = |source: i32, size: i32| f64::from(source) / f64::from(size.max(1));
    let has = side(source.0, size.0).min(side(source.1, size.1));
    let ratio = ratio.min(has).max(1.0);
    let pixels = |side: i32| (f64::from(side) * ratio).round() as i32;
    (pixels(size.0), pixels(size.1))
}

/// Like [`decode_file`], with the pixels that a screen of this ratio shows at `size`.
pub async fn decode_sharp(path: String, size: (i32, i32), ratio: f64) -> Option<gdk::Texture> {
    let file = path.clone();
    let source = gio::spawn_blocking(move || Pixbuf::file_info(file).map(|(_, w, h)| (w, h)));
    let source = source.await.ok().flatten()?;
    decode_file(path, pixels_for(source, size, ratio)).await
}

pub async fn decode_file(path: String, size: (i32, i32)) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let (width, height) = Pixbuf::file_info(&path).map(|(_, w, h)| (w, h))?;
        let (scaled, offset) = cover_rect((width, height), size);
        let pixbuf = Pixbuf::from_file_at_scale(&path, scaled.0, scaled.1, false).ok()?;
        crop_to_texture(&pixbuf, scaled, offset, size)
    })
    .await
    .ok()
    .flatten()
}

pub async fn decode_bytes(bytes: Vec<u8>, size: (i32, i32)) -> Option<gdk::Texture> {
    gio::spawn_blocking(move || {
        let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
        let pixbuf = Pixbuf::from_stream(&stream, gio::Cancellable::NONE).ok()?;
        let (scaled, offset) = cover_rect((pixbuf.width(), pixbuf.height()), size);
        let pixbuf = pixbuf.scale_simple(scaled.0, scaled.1, InterpType::Bilinear)?;
        crop_to_texture(&pixbuf, scaled, offset, size)
    })
    .await
    .ok()
    .flatten()
}

fn crop_to_texture(
    pixbuf: &Pixbuf,
    scaled: (i32, i32),
    offset: (i32, i32),
    size: (i32, i32),
) -> Option<gdk::Texture> {
    let width = pixbuf.width().min(scaled.0);
    let height = pixbuf.height().min(scaled.1);
    if width < 1 || height < 1 || size.0 < 1 || size.1 < 1 {
        return None;
    }
    let (x, y) = (offset.0.min(width - 1), offset.1.min(height - 1));
    let cropped = pixbuf.new_subpixbuf(x, y, size.0.min(width - x), size.1.min(height - y));

    Some(texture_from_pixbuf(&cropped))
}

pub fn texture_from_pixbuf(pixbuf: &Pixbuf) -> gdk::Texture {
    if !pixbuf.has_alpha() {
        return opaque_texture(pixbuf);
    }
    gdk::MemoryTexture::new(
        pixbuf.width(),
        pixbuf.height(),
        gdk::MemoryFormat::R8g8b8a8,
        &pixbuf.read_pixel_bytes(),
        usize::try_from(pixbuf.rowstride()).unwrap_or_default(),
    )
    .upcast()
}

/// Graphics cards have no pixels of three bytes: GTK would convert them on the main thread
/// while it draws the picture for the first time.
fn opaque_texture(pixbuf: &Pixbuf) -> gdk::Texture {
    let size = |side: i32| usize::try_from(side).unwrap_or_default();
    let (width, height) = (size(pixbuf.width()), size(pixbuf.height()));
    let source = pixbuf.read_pixel_bytes();
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in source.chunks(size(pixbuf.rowstride())).take(height) {
        for pixel in row[..width * 3].as_chunks::<3>().0 {
            pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], u8::MAX]);
        }
    }
    gdk::MemoryTexture::new(
        pixbuf.width(),
        pixbuf.height(),
        gdk::MemoryFormat::R8g8b8x8,
        &glib::Bytes::from_owned(pixels),
        width * 4,
    )
    .upcast()
}

#[cfg(test)]
mod tests {
    use super::pixels_for;

    #[test]
    fn sharp_pictures_are_never_blown_up() {
        assert_eq!(pixels_for((1280, 960), (400, 300), 2.0), (800, 600));
        assert_eq!(pixels_for((600, 450), (400, 300), 2.0), (600, 450));
        assert_eq!(pixels_for((100, 75), (400, 300), 2.0), (400, 300));
        // Covers the place: the shorter side decides.
        assert_eq!(pixels_for((1000, 150), (100, 100), 2.0), (150, 150));
    }
}
