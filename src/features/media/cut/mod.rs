//! Cuts a video before it is sent: a stretch of its time, and a piece of its picture.

mod strip;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};

use super::viewer::film::Film;
use crate::components::crop::{self, Crop, CropView};
use crate::components::widgets::ask_before_discarding;
use crate::libs::camera::Frame;
use crate::libs::format::format_duration;
use crate::libs::video_clip::{self, VideoClip};
use crate::libs::video_edit::{self, Area, Edit, Progress};
use strip::{Part, Range, TrimStrip};

/// Pictures in the strip.
const PICTURES: usize = 10;
const PROGRESS_TICK: Duration = Duration::from_millis(100);

/// What was cut, so that cutting again starts there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    range: Range,
    crop: Crop,
}

/// `cut` is `None` and `path` the original when nothing was changed.
pub struct Outcome {
    pub path: PathBuf,
    pub cut: Option<Cut>,
}

struct Editor {
    source: PathBuf,
    film: Rc<Film>,
    view: CropView,
    strip: TrimStrip,
    play: gtk::Button,
    times: gtk::Label,
    size: (i32, i32),
    was_playing: Cell<bool>,
}

/// `last` is an earlier cut of the same video. `on_done` gets `None` when the video can't be read
/// or written; it isn't called when the dialog is cancelled.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    source: PathBuf,
    last: Option<Cut>,
    on_done: impl Fn(Option<Outcome>) + 'static,
) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        let path = source.clone();
        let clip = gio::spawn_blocking(move || VideoClip::read(&path)).await;
        let editor = clip
            .ok()
            .flatten()
            .and_then(|clip| Editor::new(source, &clip, last));
        match editor {
            Some(editor) => show(&parent, &Rc::new(editor), Rc::new(on_done)),
            None => on_done(None),
        }
    });
}

impl Editor {
    fn new(source: PathBuf, clip: &VideoClip, last: Option<Cut>) -> Option<Self> {
        let start = last.map(|cut| cut.range.start);
        let film = Film::open_to_cut(&source.to_string_lossy(), start)?;
        let view = CropView::new(false);
        let size = (clip.first.width, clip.first.height);
        view.show(&film.paintable, size, last.map(|cut| cut.crop));
        let strip = TrimStrip::new(PICTURES);
        strip.add_css_class("trim-strip");
        let whole = Range {
            start: Duration::ZERO,
            end: clip.length,
        };
        strip.show(clip.length, last.map_or(whole, |cut| cut.range));
        let play = gtk::Button::builder()
            .css_classes(["flat", "circular"])
            .valign(gtk::Align::Center)
            .build();
        let editor = Self {
            source,
            film,
            view,
            strip,
            play,
            times: gtk::Label::builder()
                .css_classes(["dim-label", "numeric"])
                .build(),
            size,
            was_playing: Cell::default(),
        };
        editor.refresh();
        Some(editor)
    }

    fn cut(&self) -> Cut {
        Cut {
            range: self.strip.range(),
            crop: self.view.crop(),
        }
    }

    fn is_untouched(&self) -> bool {
        let range = self.strip.range();
        range.length() == self.strip.duration() && self.view.is_untouched()
    }

    fn toggle(&self) {
        let (range, film) = (self.strip.range(), &self.film);
        if !film.is_playing() && !(range.start..range.end).contains(&film.position()) {
            film.seek(range.start);
        }
        film.toggle();
    }

    fn on_time(&self) {
        let range = self.strip.range();
        if self.was_playing.get() && self.film.position() >= range.end {
            self.film.set_playing(false);
            self.film.seek(range.start);
        }
        self.was_playing.set(self.film.is_playing());
        self.strip.set_position(self.film.position());
        self.refresh();
    }

    fn refresh(&self) {
        let (icon, label) = if self.film.is_playing() {
            ("ggram-pause-symbolic", gettext("Pause"))
        } else {
            ("ggram-play-symbolic", gettext("Play"))
        };
        if self.play.icon_name().as_deref() != Some(icon) {
            self.play.set_icon_name(icon);
            self.play.set_tooltip_text(Some(&label));
            self.play
                .update_property(&[gtk::accessible::Property::Label(&label)]);
        }
        let range = self.strip.range();
        let time = |at: Duration| format_duration(at.as_secs_f64().round() as i32);
        self.times.set_label(&format!(
            "{} – {} ({})",
            time(range.start),
            time(range.end),
            time(range.length())
        ));
    }

    fn load_pictures(&self) {
        let (sender, receiver) = relm4::channel::<Frame>();
        let path = self.source.clone();
        gio::spawn_blocking(move || {
            // The dialog may be closed before the last one.
            video_clip::strip(&path, PICTURES, |frame| sender.send(frame).is_ok());
        });
        let strip = self.strip.downgrade();
        glib::spawn_future_local(async move {
            while let Some(frame) = receiver.recv().await {
                let Some(strip) = strip.upgrade() else {
                    return;
                };
                strip.add_picture(frame.texture());
            }
        });
    }
}

fn show(parent: &gtk::Widget, editor: &Rc<Editor>, on_done: Rc<dyn Fn(Option<Outcome>)>) {
    let done = gtk::Button::builder()
        .label(gettext("Done"))
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&done);

    editor.strip.update_property(&[
        gtk::accessible::Property::Label(&gettext("Length")),
        gtk::accessible::Property::Description(&gettext(
            "The arrow keys move the start, with Shift the end",
        )),
    ]);
    let time_row = gtk::Box::builder()
        .spacing(8)
        .margin_start(12)
        .margin_end(16)
        .build();
    time_row.append(&editor.play);
    time_row.append(&editor.strip);
    let weak = Rc::downgrade(editor);
    let tools = crop::tools(&editor.view, true, move || {
        if let Some(editor) = weak.upgrade() {
            let end = editor.strip.duration();
            editor.strip.set_range(Range {
                start: Duration::ZERO,
                end,
            });
            editor.refresh();
        }
    });
    let bar = gtk::ProgressBar::builder()
        .show_text(true)
        .text(gettext("Preparing the video…"))
        .valign(gtk::Align::Center)
        .margin_start(24)
        .margin_end(24)
        .focusable(true)
        .build();
    let work = gtk::Stack::new();
    work.add_child(&tools);
    work.add_child(&bar);
    let controls = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    controls.append(&time_row);
    controls.append(&editor.times);
    controls.append(&work);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&editor.view));
    toolbar.add_bottom_bar(&controls);
    let dialog = adw::Dialog::builder()
        .title(gettext("Edit Video"))
        .content_width(640)
        .content_height(680)
        .child(&toolbar)
        .default_widget(&done)
        .focus_widget(&editor.strip)
        .build();
    let (first, weak) = (editor.cut(), Rc::downgrade(editor));
    ask_before_discarding(&dialog, move || {
        weak.upgrade().is_some_and(|editor| editor.cut() != first)
    });

    connect(editor, &dialog);
    let progress = Arc::<Progress>::default();
    // It holds the film: closing the dialog has to stop it.
    let held = Cell::new(Some(editor.clone()));
    let writing = progress.clone();
    dialog.connect_closed(move |_| {
        writing.cancel();
        held.take();
    });

    let (weak, closing) = (Rc::downgrade(editor), dialog.downgrade());
    done.connect_clicked(move |button| {
        let (Some(editor), Some(dialog)) = (weak.upgrade(), closing.upgrade()) else {
            return;
        };
        editor.film.set_playing(false);
        if editor.is_untouched() {
            dialog.force_close();
            let path = editor.source.clone();
            return on_done(Some(Outcome { path, cut: None }));
        }
        button.set_sensitive(false);
        time_row.set_sensitive(false);
        editor.view.set_sensitive(false);
        work.set_visible_child(&bar);
        // Escape works only with a focus somewhere in the dialog.
        bar.grab_focus();
        follow(&bar, &progress);

        let (cut, path, size) = (editor.cut(), editor.source.clone(), editor.size);
        let (progress, on_done) = (progress.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            let writing = progress.clone();
            let edit = edit_of(cut, size);
            let path =
                gio::spawn_blocking(move || video_edit::write(&path, size, edit, &writing)).await;
            if progress.is_cancelled() {
                return;
            }
            let Some(path) = path.ok().flatten() else {
                explain_failure(&dialog);
                dialog.force_close();
                return on_done(None);
            };
            dialog.force_close();
            on_done(Some(Outcome {
                path,
                cut: Some(cut),
            }));
        });
    });
    editor.load_pictures();
    dialog.present(Some(parent));
}

fn explain_failure(dialog: &adw::Dialog) {
    let failure = adw::AlertDialog::new(
        Some(&gettext("Can't Edit This Video")),
        Some(&gettext("It can still be sent as it is.")),
    );
    failure.add_response("close", &gettext("Close"));
    failure.present(dialog.root().as_ref());
}

fn connect(editor: &Rc<Editor>, dialog: &adw::Dialog) {
    let weak = Rc::downgrade(editor);
    editor.film.watch(move || {
        let editor = weak.upgrade();
        if let Some(editor) = &editor {
            editor.on_time();
        }
        editor.is_some()
    });
    let weak = Rc::downgrade(editor);
    editor.strip.connect_moved(move |part, at| {
        if let Some(editor) = weak.upgrade() {
            if part != Part::Position {
                editor.film.set_playing(false);
            }
            editor.film.seek(at);
            editor.refresh();
        }
    });
    let weak = Rc::downgrade(editor);
    editor.play.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.toggle();
        }
    });
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(editor);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::space {
            return glib::Propagation::Proceed;
        }
        if let Some(editor) = weak.upgrade() {
            editor.toggle();
        }
        glib::Propagation::Stop
    });
    dialog.add_controller(keys);
}

fn follow(bar: &gtk::ProgressBar, progress: &Arc<Progress>) {
    let (bar, progress) = (bar.downgrade(), Arc::downgrade(progress));
    glib::timeout_add_local(PROGRESS_TICK, move || {
        let (Some(bar), Some(progress)) = (bar.upgrade(), progress.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        bar.set_fraction(progress.done());
        glib::ControlFlow::Continue
    });
}

/// The crop's frame is in parts of the shown width.
fn edit_of(cut: Cut, size: (i32, i32)) -> Edit {
    let (width, height) = if cut.crop.turns % 2 == 1 {
        (size.1, size.0)
    } else {
        size
    };
    let (frame, tall) = (cut.crop.frame, f64::from(height) / f64::from(width));
    Edit {
        start: cut.range.start,
        end: cut.range.end,
        turns: cut.crop.turns,
        is_mirrored: cut.crop.is_mirrored,
        area: Area {
            x: frame.x,
            y: frame.y / tall,
            width: frame.width,
            height: frame.height / tall,
        },
    }
}
