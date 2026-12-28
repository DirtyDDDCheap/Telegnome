//! Draws the vector animations of TGS stickers (gzipped Lottie files) with ThorVG.

use std::ffi::{CStr, c_char, c_float, c_int, c_uint, c_void};
use std::ptr;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use relm4::gtk::{gdk, glib, prelude::*};

use super::animation::Frame;
use super::{gzip, svg, trim};

const SUCCESS: c_int = 0;
/// Premultiplied; blue comes first in memory.
const ARGB8888: c_int = 1;
const DEFAULT_ENGINE: c_int = 1;
const LOTTIE: &CStr = c"lottie+json";
const NO_DIRECTORY: &CStr = c"";
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[link(name = "thorvg-1")]
unsafe extern "C" {
    fn tvg_engine_init(threads: c_uint) -> c_int;
    fn tvg_swcanvas_create(option: c_int) -> *mut c_void;
    fn tvg_swcanvas_set_target(
        canvas: *mut c_void,
        buffer: *mut u32,
        stride: u32,
        width: u32,
        height: u32,
        colorspace: c_int,
    ) -> c_int;
    fn tvg_canvas_add(canvas: *mut c_void, paint: *mut c_void) -> c_int;
    fn tvg_canvas_update(canvas: *mut c_void) -> c_int;
    fn tvg_canvas_draw(canvas: *mut c_void, clear: bool) -> c_int;
    fn tvg_canvas_sync(canvas: *mut c_void) -> c_int;
    fn tvg_canvas_destroy(canvas: *mut c_void) -> c_int;
    fn tvg_animation_new() -> *mut c_void;
    fn tvg_animation_get_picture(animation: *mut c_void) -> *mut c_void;
    fn tvg_animation_set_frame(animation: *mut c_void, frame: c_float) -> c_int;
    fn tvg_animation_get_total_frame(animation: *mut c_void, count: *mut c_float) -> c_int;
    fn tvg_animation_get_duration(animation: *mut c_void, seconds: *mut c_float) -> c_int;
    fn tvg_animation_del(animation: *mut c_void) -> c_int;
    fn tvg_picture_load_data(
        picture: *mut c_void,
        data: *const c_char,
        size: u32,
        mimetype: *const c_char,
        directory: *const c_char,
        copy: bool,
    ) -> c_int;
    fn tvg_picture_set_size(picture: *mut c_void, width: c_float, height: c_float) -> c_int;
}

type Job = Box<dyn FnOnce() + Send>;

/// Runs `job` on the one thread that calls ThorVG, whose drawings share memory.
pub fn run(job: impl FnOnce() + Send + 'static) {
    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (sender, receiver) = channel::<Job>();
        thread::Builder::new()
            .name("lottie".into())
            .spawn(move || {
                // SAFETY: called once, before any other ThorVG function.
                unsafe { tvg_engine_init(2) };
                receiver.into_iter().for_each(|job| job());
            })
            .expect("a thread can start");
        sender
    });
    let _ = jobs.send(Box::new(job));
}

/// Made, used and dropped only within [`run`].
pub struct Lottie {
    canvas: *mut c_void,
    animation: *mut c_void,
    buffer: Vec<u32>,
    size: (u32, u32),
    /// Frames of the file; `step` of them pass per drawn one.
    total: f32,
    step: f32,
    interval: Duration,
    position: f32,
}

// SAFETY: nothing in it is tied to a thread, and one thread at a time uses it (see `run`).
unsafe impl Send for Lottie {}

impl Lottie {
    pub fn open(path: &str, size: (i32, i32), min_interval: Duration) -> Option<Self> {
        Self::from_json(&gzip::unpack(path).ok()?, size, min_interval)
    }

    /// For [`Lottie::svg`]: what it draws itself lacks parts.
    pub fn open_for_svg(path: &str, size: (i32, i32), min_interval: Duration) -> Option<Self> {
        let json = trim::mark(&gzip::unpack(path).ok()?)?;
        Self::from_json(&json, size, min_interval)
    }

    fn from_json(json: &[u8], size: (i32, i32), min_interval: Duration) -> Option<Self> {
        let size = (u32::try_from(size.0).ok()?, u32::try_from(size.1).ok()?);
        let length = usize::try_from(size.0.checked_mul(size.1)?).ok()?;
        if length == 0 {
            return None;
        }

        // SAFETY: both are owned by the value from here on; `drop` frees them.
        let mut this = unsafe {
            Self {
                canvas: tvg_swcanvas_create(DEFAULT_ENGINE),
                animation: tvg_animation_new(),
                buffer: vec![0; length],
                size,
                total: 0.0,
                step: 1.0,
                interval: FRAME_INTERVAL,
                position: 0.0,
            }
        };
        this.load(json).then_some(())?;

        let mut seconds = 0.0;
        // SAFETY: the animation is alive and the pointers are to locals.
        unsafe {
            tvg_animation_get_total_frame(this.animation, &raw mut this.total);
            tvg_animation_get_duration(this.animation, &raw mut seconds);
        }
        if !(this.total >= 1.0 && seconds > 0.0) {
            return None;
        }
        let interval = seconds / this.total;
        this.step = (min_interval.as_secs_f32() / interval).round().max(1.0);
        this.interval = Duration::try_from_secs_f32(interval * this.step).ok()?;
        Some(this)
    }

    fn load(&mut self, json: &[u8]) -> bool {
        let Ok(length) = u32::try_from(json.len()) else {
            return false;
        };
        if self.canvas.is_null() || self.animation.is_null() {
            return false;
        }
        // SAFETY: the canvas and the animation are alive, ThorVG copies `json`, and `buffer`
        // has `size` pixels and is never resized.
        unsafe {
            let picture = tvg_animation_get_picture(self.animation);
            tvg_swcanvas_set_target(
                self.canvas,
                self.buffer.as_mut_ptr(),
                self.size.0,
                self.size.0,
                self.size.1,
                ARGB8888,
            ) == SUCCESS
                && tvg_picture_load_data(
                    picture,
                    json.as_ptr().cast(),
                    length,
                    LOTTIE.as_ptr(),
                    NO_DIRECTORY.as_ptr(),
                    true,
                ) == SUCCESS
                && tvg_picture_set_size(picture, self.size.0 as f32, self.size.1 as f32) == SUCCESS
                && tvg_canvas_add(self.canvas, picture) == SUCCESS
        }
    }

    /// The frame that was drawn last, as an SVG picture, if this is from [`Lottie::open_for_svg`].
    pub fn svg(&self) -> String {
        // SAFETY: the animation is alive, and only one thread uses ThorVG.
        unsafe { svg::write(tvg_animation_get_picture(self.animation), self.size) }
    }

    /// Goes on with the drawn frame number `index`.
    pub fn seek(&mut self, index: usize) {
        self.position = index as f32 * self.step;
    }

    pub fn next(&mut self) -> Option<Frame> {
        // SAFETY: the canvas and the animation are alive; `sync` ends all writes to `buffer`.
        let is_drawn = unsafe {
            // Fails when the frame is the current one already.
            tvg_animation_set_frame(self.animation, self.position);
            tvg_canvas_update(self.canvas);
            tvg_canvas_draw(self.canvas, true) == SUCCESS && tvg_canvas_sync(self.canvas) == SUCCESS
        };
        if !is_drawn {
            return None;
        }

        self.position += self.step;
        let is_last = self.position >= self.total;
        if is_last {
            self.position = 0.0;
        }
        let bytes: Vec<u8> = self.buffer.iter().flat_map(|p| p.to_ne_bytes()).collect();
        let texture = gdk::MemoryTexture::new(
            self.size.0.cast_signed(),
            self.size.1.cast_signed(),
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &glib::Bytes::from_owned(bytes),
            self.size.0 as usize * 4,
        );
        Some(Frame {
            texture: texture.upcast(),
            duration: self.interval,
            is_last,
        })
    }
}

impl Drop for Lottie {
    fn drop(&mut self) {
        // SAFETY: they are freed once; the canvas goes first, for it uses the picture.
        unsafe {
            if !self.canvas.is_null() {
                tvg_canvas_destroy(ptr::replace(&raw mut self.canvas, ptr::null_mut()));
            }
            if !self.animation.is_null() {
                tvg_animation_del(ptr::replace(&raw mut self.animation, ptr::null_mut()));
            }
        }
    }
}
