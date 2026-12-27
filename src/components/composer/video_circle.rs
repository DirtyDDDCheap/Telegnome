//! The camera's picture in a circle over the chat while a video message is recorded, with the
//! time that is used up as a ring around it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk::prelude::*;
use relm4::{adw, gtk};

use super::camera_dialog::save;
use super::record::{Event, Take};
use crate::features::player::screen::draw_ring;
use crate::libs::camera::{self, Frame};
use crate::libs::sound::OnFrame;
use crate::libs::video_note::{self, MAX_DURATION, Sources, VideoRecorder};

const RING_SIDE: i32 = 282;
const RING_WIDTH: f64 = 4.0;
/// From the outside of the ring to the picture.
const PICTURE_INSET: i32 = 9;

#[derive(Clone)]
pub struct VideoCircle {
    pub root: gtk::Overlay,
    ring: gtk::DrawingArea,
    picture: gtk::Picture,
    spinner: adw::Spinner,
    /// Of the longest message, from 0 to 1.
    progress: Rc<Cell<f64>>,
}

impl VideoCircle {
    pub fn new() -> Self {
        let progress = Rc::new(Cell::new(0.0));
        let ring = gtk::DrawingArea::builder()
            .css_classes(["video-ring"])
            .content_width(RING_SIDE)
            .content_height(RING_SIDE)
            .build();
        let shown = progress.clone();
        ring.set_draw_func(move |ring, cr, width, height| {
            draw_ring(ring, cr, (width, height), RING_WIDTH, shown.get());
        });

        let picture = gtk::Picture::builder()
            .css_classes(["video-circle", "camera-picture"])
            .content_fit(gtk::ContentFit::Cover)
            .overflow(gtk::Overflow::Hidden)
            .margin_top(PICTURE_INSET)
            .margin_bottom(PICTURE_INSET)
            .margin_start(PICTURE_INSET)
            .margin_end(PICTURE_INSET)
            .build();
        let spinner = adw::Spinner::builder()
            .css_classes(["video-circle-spinner"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(32)
            .height_request(32)
            .build();
        let root = gtk::Overlay::builder()
            .css_classes(["video-recorder"])
            .child(&ring)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        root.add_overlay(&picture);
        root.add_overlay(&spinner);
        Self {
            root,
            ring,
            picture,
            spinner,
            progress,
        }
    }

    /// Turns the camera on, `so_far` into the message. The first use asks for access to it.
    pub fn record(&self, so_far: Duration, on_event: impl Fn(Event) + 'static) -> VideoSession {
        self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        self.spinner.set_visible(true);
        self.show_progress(part_of_longest(so_far));
        self.root.set_visible(true);

        let session = VideoSession {
            recorder: Rc::default(),
            is_over: Rc::default(),
            root: self.root.clone(),
        };
        let (recorder, is_over) = (session.recorder.clone(), session.is_over.clone());
        let circle = self.clone();
        let on_event = Rc::new(on_event);
        relm4::spawn_local(async move {
            let (sender, receiver) = relm4::channel::<Frame>();
            let last: Rc<RefCell<Option<Frame>>> = Rc::default();
            let started = match camera::request_access().await {
                // The user may let go while the desktop asks.
                Ok(_) if is_over.get() => return,
                Ok(remote) => {
                    let (on_event, last, circle) = (on_event.clone(), last.clone(), circle.clone());
                    Sources::of_devices(remote.as_ref()).and_then(|sources| {
                        VideoRecorder::start(
                            &sources,
                            remote,
                            move |frame| sender.emit(frame),
                            move |event| on_event(circle.translate(event, so_far, &last)),
                        )
                    })
                }
                Err(error) => Err(error),
            };
            match started {
                Ok(started) => *recorder.borrow_mut() = Some(started),
                Err(error) => return on_event(Event::Failed(error)),
            }

            while let Some(frame) = receiver.recv().await {
                if is_over.get() {
                    return;
                }
                circle.spinner.set_visible(false);
                circle.picture.set_paintable(Some(&frame.texture()));
                last.replace(Some(frame));
            }
        });
        session
    }

    /// Shows a recording that is paused.
    pub fn review(&self) -> OnFrame {
        self.spinner.set_visible(false);
        self.show_progress(0.0);
        self.root.set_visible(true);
        let (sender, receiver) = relm4::channel::<Frame>();
        let picture = self.picture.clone();
        relm4::spawn_local(async move {
            while let Some(frame) = receiver.recv().await {
                picture.set_paintable(Some(&frame.texture()));
            }
        });
        Box::new(move |frame| sender.emit(frame))
    }

    pub fn show_progress(&self, progress: f64) {
        self.progress.set(progress);
        self.ring.queue_draw();
    }

    fn translate(
        &self,
        event: video_note::Event,
        so_far: Duration,
        last: &RefCell<Option<Frame>>,
    ) -> Event {
        match event {
            video_note::Event::Level { level, elapsed } => {
                self.show_progress(part_of_longest(so_far + elapsed));
                Event::Level { level, elapsed }
            }
            video_note::Event::Done(clip) => {
                let thumbnail: Option<PathBuf> =
                    last.borrow().as_ref().and_then(|frame| save(frame).ok());
                Event::Done(Take::Video { clip, thumbnail })
            }
            video_note::Event::Failed(error) => Event::Failed(error),
        }
    }
}

fn part_of_longest(elapsed: Duration) -> f64 {
    elapsed.div_duration_f64(MAX_DURATION).min(1.0)
}

/// One video message in the making. Dropping it turns the camera off and hides the circle.
pub struct VideoSession {
    /// `None` until the desktop allowed the camera.
    recorder: Rc<RefCell<Option<VideoRecorder>>>,
    is_over: Rc<Cell<bool>>,
    root: gtk::Overlay,
}

impl VideoSession {
    pub fn stop(&self) -> bool {
        let recorder = self.recorder.borrow();
        recorder.as_ref().map(VideoRecorder::stop).is_some()
    }

    pub fn cancel(self) {
        if let Some(recorder) = self.recorder.take() {
            recorder.cancel();
        }
    }
}

impl Drop for VideoSession {
    fn drop(&mut self) {
        self.is_over.set(true);
        self.root.set_visible(false);
    }
}
