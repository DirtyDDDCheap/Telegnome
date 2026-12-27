//! Cuts a video before it is sent: a stretch of its time, and a piece of its picture.

mod quality;
mod work;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};

use super::viewer::film::Film;
use crate::components::crop::{self, Crop, CropView};
use crate::components::trim_strip::{Part, Range, TrimStrip};
use crate::components::widgets::{changes_question, stop_or_ask_before_closing};
use crate::libs::camera::Frame;
use crate::libs::format::format_duration;
use crate::libs::video_clip::{self, VideoClip};
use crate::libs::video_edit::{self, Area, Edit, Quality, Source, Target};
use quality::{Choice, QualityLine};
use work::Work;

/// Pictures in the strip.
const PICTURES: usize = 10;

/// What was cut, so that cutting again starts there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    range: Range,
    crop: Crop,
    quality: Option<Quality>,
    pub is_silent: bool,
    /// Plays by itself in a loop, without sound and controls.
    pub is_gif: bool,
}

/// `cut` is `None` and `path` the original when nothing was changed.
pub struct Outcome {
    pub path: PathBuf,
    pub cut: Option<Cut>,
}

struct Editor {
    source: Source,
    film: Rc<Film>,
    view: CropView,
    strip: TrimStrip,
    play: gtk::Button,
    times: gtk::Label,
    silent: gtk::ToggleButton,
    gif: gtk::ToggleButton,
    quality: Rc<QualityLine>,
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
    // A double click opens one editor only.
    parent.set_can_target(false);
    glib::spawn_future_local(async move {
        let path = source.clone();
        let clip = gio::spawn_blocking(move || VideoClip::read(&path)).await;
        parent.set_can_target(true);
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
            source: Source {
                bytes: std::fs::metadata(&source).ok()?.len().try_into().ok()?,
                path: source,
                size,
                length: clip.length,
                has_sound: clip.has_sound,
            },
            film,
            view,
            strip,
            play,
            times: gtk::Label::builder()
                .css_classes(["dim-label", "numeric"])
                .build(),
            silent: toggle(&gettext("Remove Sound")),
            gif: toggle(&gettext("Send as GIF")),
            quality: QualityLine::new(last.and_then(|cut| cut.quality)),
            was_playing: Cell::default(),
        };
        editor.gif.set_label(&gettext("GIF"));
        editor.silent.set_visible(clip.has_sound);
        editor
            .silent
            .set_active(last.is_some_and(|cut| cut.is_silent));
        editor.gif.set_active(last.is_some_and(|cut| cut.is_gif));
        editor.refresh();
        Some(editor)
    }

    fn cut(&self) -> Cut {
        Cut {
            range: self.strip.range(),
            crop: self.view.crop(),
            quality: self.quality.chosen(),
            is_silent: self.silent.is_active(),
            is_gif: self.gif.is_active(),
        }
    }

    fn target(&self) -> Target {
        let cut = self.cut();
        let is_whole = cut.range.length() == self.strip.duration() && self.view.is_untouched();
        Target {
            edit: if is_whole {
                Edit::whole(self.source.length)
            } else {
                cut.edit(self.source.size)
            },
            quality: cut.quality,
            has_sound: self.source.has_sound && !cut.is_silent && !cut.is_gif,
        }
    }

    /// Whether the file can go as it is.
    fn keeps_file(&self, target: &Target) -> bool {
        self.source.is_whole(target.edit)
            && target.quality.is_none()
            && target.has_sound == self.source.has_sound
            && (!self.gif.is_active() || video_edit::is_mp4(&self.source.path))
    }

    fn refresh_quality(&self) {
        let target = self.target();
        let choice = |quality| {
            let target = Target { quality, ..target };
            (quality, self.source.expected_bytes(&target))
        };
        let qualities = self.source.qualities(target.edit, target.has_sound);
        let mut choices: Vec<Choice> = qualities.into_iter().map(Some).map(choice).collect();
        choices.push(choice(None));
        self.quality
            .show(choices, self.source.is_whole(target.edit));
    }

    fn refresh_sound(&self) {
        let is_silent = self.silent.is_active() || self.gif.is_active();
        self.film.set_silent(is_silent);
        self.silent.set_icon_name(if is_silent {
            "ggram-volume-off-symbolic"
        } else {
            "ggram-volume-symbolic"
        });
        // A GIF has no sound anyway.
        self.silent.set_sensitive(!self.gif.is_active());
        self.refresh_quality();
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
        let path = self.source.path.clone();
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
            editor.silent.set_active(false);
            editor.gif.set_active(false);
            editor.quality.reset();
            editor.refresh();
            editor.refresh_quality();
        }
    });
    let writing = Work::new();
    let work = gtk::Stack::new();
    work.add_child(&tools);
    work.add_child(&writing.bar);
    let controls = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    controls.append(&time_row);
    let kinds = gtk::Box::builder().spacing(6).margin_end(16).build();
    kinds.append(&editor.silent);
    kinds.append(&editor.gif);
    let line = gtk::CenterBox::new();
    line.set_center_widget(Some(&editor.times));
    line.set_end_widget(Some(&kinds));
    controls.append(&line);
    controls.append(&editor.quality.root);
    editor.refresh_sound();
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
    let show_work = {
        let (done, tools) = (done.clone(), tools.clone());
        let quality = editor.quality.root.clone();
        let (view, bar) = (editor.view.clone(), writing.bar.clone());
        Rc::new(move |is_busy: bool| {
            done.set_sensitive(!is_busy);
            for part in [
                time_row.upcast_ref::<gtk::Widget>(),
                line.upcast_ref(),
                quality.upcast_ref(),
            ] {
                part.set_sensitive(!is_busy);
            }
            view.set_sensitive(!is_busy);
            if is_busy {
                work.set_visible_child(&bar);
            } else {
                work.set_visible_child(&tools);
                view.grab_focus();
            }
        })
    };
    let (first, weak) = (editor.cut(), Rc::downgrade(editor));
    let (stopping, stopped) = (writing.clone(), show_work.clone());
    stop_or_ask_before_closing(
        &dialog,
        move || {
            let was_busy = stopping.stop();
            if was_busy {
                stopped(false);
            }
            was_busy
        },
        move || {
            let editor = weak.upgrade()?;
            (editor.cut() != first).then(changes_question)
        },
    );

    connect(editor, &dialog);
    // It holds the film: closing the dialog has to stop it.
    let held = Cell::new(Some(editor.clone()));
    let closed = writing.clone();
    dialog.connect_closed(move |_| {
        closed.stop();
        held.take();
    });

    let (weak, closing) = (Rc::downgrade(editor), dialog.downgrade());
    done.connect_clicked(move |_| {
        let (Some(editor), Some(dialog)) = (weak.upgrade(), closing.upgrade()) else {
            return;
        };
        editor.film.set_playing(false);
        let (cut, target) = (editor.cut(), editor.target());
        if editor.keeps_file(&target) {
            dialog.force_close();
            let path = editor.source.path.clone();
            let cut = (cut.is_silent || cut.is_gif).then_some(cut);
            return on_done(Some(Outcome { path, cut }));
        }
        show_work(true);
        let progress = writing.start();
        let (source, on_done) = (editor.source.clone(), on_done.clone());
        glib::spawn_future_local(async move {
            let shared = progress.clone();
            let write = move || video_edit::write(&source, &target, &shared);
            let path = gio::spawn_blocking(write).await;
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

fn toggle(name: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .tooltip_text(name)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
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
            editor.refresh_quality();
        }
    });
    let weak = Rc::downgrade(editor);
    editor.play.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.toggle();
        }
    });
    for button in [&editor.silent, &editor.gif] {
        let weak = Rc::downgrade(editor);
        button.connect_active_notify(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.refresh_sound();
            }
        });
    }
    let weak = Rc::downgrade(editor);
    editor.view.connect_framed(move || {
        if let Some(editor) = weak.upgrade() {
            editor.refresh_quality();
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

impl Cut {
    /// `size` is that of the picture as it is seen.
    fn edit(self, size: (i32, i32)) -> Edit {
        let (width, height) = if self.crop.turns % 2 == 1 {
            (size.1, size.0)
        } else {
            size
        };
        // The crop's frame is in parts of the shown width.
        let (frame, tall) = (self.crop.frame, f64::from(height) / f64::from(width));
        Edit {
            start: self.range.start,
            end: self.range.end,
            turns: self.crop.turns,
            is_mirrored: self.crop.is_mirrored,
            area: Area {
                x: frame.x,
                y: frame.y / tall,
                width: frame.width,
                height: frame.height / tall,
            },
        }
    }
}
