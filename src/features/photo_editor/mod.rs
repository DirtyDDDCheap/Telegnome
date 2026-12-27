//! Edits a picture before it is sent: crops it, draws and writes on it, puts stickers on it and
//! changes its light and colors.

mod adjust;
mod canvas;
mod dials;
mod export;
mod handles;
mod model;
mod paint;
mod pixels;
mod state;
mod stickers;
mod text;
mod tools;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};

use crate::components::crop::{self, CropView};
use crate::components::widgets::ask_before_discarding;
use crate::features::picker::{self, Decoration};
use adjust::{Dial, Look};
use canvas::Canvas;
use dials::Dials;
pub use model::Edit;
use model::{Align, Pen, Text, TextStyle};
use pixels::Pixels;
use state::{PenStyle, State, Tool};
use tools::{Tools, color};

/// Sharp in the largest window on a HiDPI screen.
const SHOWN_MAX: f64 = 2048.0;
const WIDTH: i32 = 1000;
const HEIGHT: i32 = 780;
/// Below this, in sp, the modes are icons and the sliders lie under the picture.
const NARROW: f64 = 760.0;
/// Of a new sticker, in parts of the picture's long side.
const STICKER: f64 = 0.3;

/// `edit` is `None` and `path` the original when nothing was changed.
pub struct Edited {
    pub path: PathBuf,
    pub edit: Option<Edit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Crop,
    Draw,
    Text,
    Stickers,
    Adjust,
}

impl Mode {
    const ALL: [Mode; 5] = [
        Mode::Crop,
        Mode::Draw,
        Mode::Text,
        Mode::Stickers,
        Mode::Adjust,
    ];

    fn label(self) -> String {
        match self {
            Mode::Crop => gettext("Crop"),
            Mode::Draw => gettext("Draw"),
            Mode::Text => gettext("Text"),
            Mode::Stickers => gettext("Stickers"),
            Mode::Adjust => gettext("Adjust"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Mode::Crop => "ggram-crop-symbolic",
            Mode::Draw => "ggram-pen-symbolic",
            Mode::Text => "ggram-text-box-symbolic",
            Mode::Stickers => "ggram-emoji-symbolic",
            Mode::Adjust => "ggram-settings-symbolic",
        }
    }
}

/// The pens and the look of texts, as they were left in the last picture.
#[derive(Clone)]
struct Habits {
    pens: [PenStyle; 6],
    pen: Pen,
    text: Text,
}

impl Habits {
    fn new() -> Self {
        let style = |hex, level| PenStyle {
            color: color(hex),
            level,
        };
        let red = 0xff_453a;
        Self {
            pens: [
                style(red, 0.23),
                style(0xff_8a00, 0.23),
                style(0xff_d60a, 0.75),
                style(0x34_c759, 0.4),
                style(red, 0.5),
                style(red, 0.5),
            ],
            pen: Pen::Line,
            text: Text {
                text: String::new(),
                family: text::families().swap_remove(0),
                size: 0.3,
                style: TextStyle::default(),
                align: Align::default(),
                color: color(red),
            },
        }
    }
}

thread_local! {
    static HABITS: RefCell<Option<Habits>> = const { RefCell::new(None) };
}

struct Editor {
    canvas: Canvas,
    view: CropView,
    pages: gtk::Stack,
    bars: gtk::Stack,
    tools: Rc<Tools>,
    dials: Dials,
    modes: adw::ToggleGroup,
    mode: Cell<Mode>,
    undo: gtk::Button,
    redo: gtk::Button,
    zoom_out: gtk::Button,
    /// What it was when the window opened, once the picture is there.
    first: RefCell<Option<Edit>>,
    is_adjusting: Cell<bool>,
}

/// `last` is an earlier edit of the same picture. `on_done` gets `None` when the picture can't
/// be read; it isn't called when the user changes their mind.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    source: PathBuf,
    last: Option<Edit>,
    on_done: impl Fn(Option<Edited>) + 'static,
) {
    let editor = Editor::new();
    let done = gtk::Button::builder()
        .label(gettext("Done"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::builder()
        .title_widget(&editor.modes)
        .build();
    header.pack_start(&editor.undo);
    header.pack_start(&editor.redo);
    header.pack_end(&done);
    editor.modes.set_sensitive(false);

    let page = gtk::Overlay::builder().child(&editor.pages).build();
    page.add_overlay(&editor.zoom_out);
    let content = gtk::Box::default();
    content.append(&page);
    content.append(&editor.dials.root);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    toolbar.add_bottom_bar(&editor.bars);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&toolbar));
    let dialog = adw::Dialog::builder()
        .title(gettext("Edit Photo"))
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .width_request(360)
        .height_request(294)
        .child(&toasts)
        .default_widget(&done)
        .build();
    toolbar.add_controller(shortcuts(&editor));
    dialog.add_breakpoint(narrow(&editor, &content));

    let weak = Rc::downgrade(&editor);
    ask_before_discarding(&dialog, move || {
        weak.upgrade().is_some_and(|editor| {
            editor.canvas.stop_typing();
            let first = editor.first.borrow();
            first.is_some() && *first != editor.edit()
        })
    });

    let on_done = Rc::new(on_done);
    let (weak, closing) = (Rc::downgrade(&editor), dialog.downgrade());
    let (path, finish) = (source.clone(), on_done.clone());
    done.connect_clicked(move |button| {
        let Some(editor) = weak.upgrade() else { return };
        editor.canvas.stop_typing();
        let Some(edit) = editor.edit() else { return };
        button.set_sensitive(false);
        let (path, finish, closing) = (path.clone(), finish.clone(), closing.clone());
        let (button, toasts) = (button.clone(), toasts.clone());
        glib::spawn_future_local(async move {
            let edited = if edit == Edit::default() {
                Some(Edited { path, edit: None })
            } else {
                let drawn = edit.clone();
                let saved = gio::spawn_blocking(move || export::save(&path, &drawn)).await;
                saved.ok().flatten().map(|path| Edited {
                    path,
                    edit: Some(edit),
                })
            };
            if edited.is_none() {
                button.set_sensitive(true);
                toasts.add_toast(adw::Toast::new(&gettext(
                    "Couldn't save the edited photo. Your changes are still here, try again",
                )));
                return;
            }
            if let Some(dialog) = closing.upgrade() {
                dialog.force_close();
            }
            finish(edited);
        });
    });

    let (weak, closing) = (Rc::downgrade(&editor), dialog.downgrade());
    glib::spawn_future_local(async move {
        let opened = gio::spawn_blocking(move || Pixels::open(&source, Some(SHOWN_MAX))).await;
        // The user may close the window while the picture loads.
        let (Some(editor), Some(dialog)) = (weak.upgrade(), closing.upgrade()) else {
            return;
        };
        let Some((picture, size)) = opened.ok().flatten() else {
            dialog.force_close();
            return on_done(None);
        };
        editor.open(picture, size, last.unwrap_or_default());
        editor.modes.set_sensitive(true);
        done.set_sensitive(true);
    });
    // The editor lives as long as its window.
    dialog.connect_closed(move |_| editor.keep_habits());
    dialog.present(Some(parent));
}

impl Editor {
    fn new() -> Rc<Self> {
        let canvas = Canvas::new();
        let view = CropView::new(false);
        crop::describe(&view);
        let tools = Tools::new(&canvas);
        let crop_tools = crop::tools(&view, true, || {});
        crop_tools.set_valign(gtk::Align::Center);
        let bars = gtk::Stack::new();
        bars.add_named(&crop_tools, Some("crop"));
        bars.add_named(&tools.root, Some("canvas"));
        let pages = gtk::Stack::new();
        pages.add_named(&view, Some("crop"));
        pages.add_named(&canvas, Some("canvas"));

        let modes = adw::ToggleGroup::builder().css_classes(["round"]).build();
        for mode in Mode::ALL {
            let toggle = adw::Toggle::builder().label(mode.label()).build();
            modes.add(toggle);
        }
        let zoom_out = gtk::Button::builder()
            .icon_name("ggram-zoom-out-symbolic")
            .css_classes(["osd", "circular"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .margin_end(12)
            .margin_bottom(12)
            .visible(false)
            .build();
        describe(&zoom_out, &gettext("Zoom Out"));
        let step = |icon, label: String| {
            let button = gtk::Button::from_icon_name(icon);
            describe(&button, &label);
            button.set_sensitive(false);
            button
        };
        let editor = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let (turned, reset) = (weak.clone(), weak.clone());
            let dials = Dials::new(
                move |dial, value| {
                    if let Some(editor) = turned.upgrade() {
                        editor.turn(dial, value);
                    }
                },
                move || {
                    if let Some(editor) = reset.upgrade() {
                        editor.set_look("", |look| *look = Look::default());
                    }
                },
            );
            Self {
                canvas,
                view,
                pages,
                bars,
                tools,
                dials,
                modes,
                mode: Cell::new(Mode::Crop),
                undo: step("edit-undo-symbolic", gettext("Undo")),
                redo: step("edit-redo-symbolic", gettext("Redo")),
                zoom_out,
                first: RefCell::default(),
                is_adjusting: Cell::default(),
            }
        });
        editor.connect();
        editor.sync();
        editor
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.canvas.connect_changed(move || {
            if let Some(editor) = weak.upgrade() {
                editor.sync();
            }
        });
        let weak = Rc::downgrade(self);
        self.modes.connect_active_notify(move |modes| {
            let mode = Mode::ALL.get(modes.active() as usize).copied();
            if let (Some(editor), Some(mode)) = (weak.upgrade(), mode) {
                editor.set_mode(mode);
            }
        });
        for (button, is_undo) in [(&self.undo, true), (&self.redo, false)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(editor) = weak.upgrade() {
                    editor.step(is_undo);
                }
            });
        }
        let weak = Rc::downgrade(self);
        self.zoom_out.connect_clicked(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.canvas.zoom_by(0.0);
                editor.canvas.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        let stickers = picker::decoration_popover(move |picked| {
            if let Some(editor) = weak.upgrade() {
                editor.add_sticker(picked);
            }
        });
        self.tools.add_sticker.set_popover(Some(&stickers));
    }

    fn open(self: &Rc<Self>, picture: Pixels, size: model::Point, edit: Edit) {
        let habits = HABITS.with_borrow(Clone::clone).unwrap_or_else(Habits::new);
        self.first.replace(Some(edit.clone()));
        self.canvas.show(State::new(
            picture,
            size,
            edit,
            habits.pens,
            habits.pen,
            habits.text,
        ));
        self.adjust();
        self.show_crop();
        self.view.grab_focus();
    }

    fn keep_habits(&self) {
        let habits = self.canvas.read(|state| Habits {
            pens: state.pens,
            pen: state.pen,
            text: state.text.clone(),
        });
        if habits.is_some() {
            HABITS.set(habits);
        }
    }

    /// With the crop as it is in the frame now.
    fn edit(&self) -> Option<Edit> {
        let mut edit = self.canvas.read(|state| state.edit.clone())?;
        if self.mode.get() == Mode::Crop {
            edit.crop = (!self.view.is_untouched()).then(|| self.view.crop());
        }
        Some(edit)
    }

    fn set_mode(self: &Rc<Self>, mode: Mode) {
        let last = self.mode.get();
        if last == mode {
            return;
        }
        self.canvas.stop_typing();
        let edit = self.edit();
        self.mode.set(mode);
        self.canvas.change(|state| {
            if let Some(edit) = edit
                && last == Mode::Crop
            {
                state.edit.crop = edit.crop;
                (state.zoom, state.pan) = (1.0, (0.0, 0.0));
            }
            state.deselect();
            state.tool = match mode {
                Mode::Draw => Tool::Draw,
                Mode::Text => Tool::Text,
                Mode::Crop | Mode::Stickers | Mode::Adjust => Tool::Select,
            };
        });
        if mode == Mode::Crop {
            self.show_crop();
        } else {
            self.canvas.grab_focus();
        }
        let has_marks = self.canvas.read(|state| !state.edit.marks.is_empty());
        if mode == Mode::Stickers && has_marks == Some(false) {
            self.tools.add_sticker.popup();
        }
    }

    /// The crop frame lies over the picture with everything that is on it.
    fn show_crop(&self) {
        let shown = self.canvas.read(|state| {
            let edit = Edit {
                strokes: state.edit.strokes.clone(),
                marks: state.edit.marks.clone(),
                ..Edit::default()
            };
            let drawn = (edit != Edit::default())
                .then(|| export::render(&state.adjusted, state.size, &edit))
                .flatten();
            let texture = drawn.map_or_else(|| state.picture.clone(), |drawn| drawn.texture());
            (texture, state.size, state.edit.crop)
        });
        if let Some((texture, size, crop)) = shown {
            self.view
                .show(&texture, (size.0 as i32, size.1 as i32), crop);
        }
    }

    fn sync(&self) {
        let mode = self.mode.get();
        let is_crop = mode == Mode::Crop;
        let page = if is_crop { "crop" } else { "canvas" };
        self.pages.set_visible_child_name(page);
        self.bars.set_visible_child_name(page);
        self.bars.set_visible(mode != Mode::Adjust);
        self.dials.root.set_visible(mode == Mode::Adjust);
        // Hidden, it still decides how tall the bar is.
        self.tools.sync(if is_crop { Mode::Draw } else { mode });
        self.canvas.read(|state| {
            self.undo.set_sensitive(!is_crop && state.can_undo());
            self.redo.set_sensitive(!is_crop && state.can_redo());
            self.zoom_out.set_visible(!is_crop && state.zoom > 1.01);
            self.dials.show(&state.edit.look);
        });
    }

    fn step(self: &Rc<Self>, is_undo: bool) {
        if self.mode.get() == Mode::Crop {
            return;
        }
        self.canvas.stop_typing();
        if self.canvas.change(|state| state.step(is_undo)) == Some(true) {
            self.adjust();
        }
    }

    fn turn(self: &Rc<Self>, dial: Dial, value: f32) {
        self.set_look("look", |look| look.set(dial, value));
    }

    fn set_look(self: &Rc<Self>, change: &'static str, set: impl FnOnce(&mut Look)) {
        self.canvas.change(|state| {
            state.record(change);
            set(&mut state.edit.look);
        });
        self.adjust();
    }

    /// One picture at a time; what changed meanwhile comes next.
    fn adjust(self: &Rc<Self>) {
        if self.is_adjusting.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(editor) = weak.upgrade() {
                let wanted = editor.canvas.read(|state| {
                    let look = state.edit.look;
                    (look != state.look).then(|| (look, state.picked.clone()))
                });
                let Some(Some((look, picked))) = wanted else {
                    editor.is_adjusting.set(false);
                    return;
                };
                drop(editor);
                let adjusted = gio::spawn_blocking(move || adjust::apply(&picked, &look)).await;
                let (Some(editor), Ok(adjusted)) = (weak.upgrade(), adjusted) else {
                    return;
                };
                editor
                    .canvas
                    .change(|state| state.set_adjusted(adjusted, look));
                if editor.mode.get() == Mode::Crop {
                    editor.show_crop();
                }
            }
        });
    }

    fn add_sticker(self: &Rc<Self>, picked: Decoration) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let picture = match picked {
                Decoration::Emoji(text) => stickers::emoji(&text).map(|picture| (picture, None)),
                Decoration::Sticker(sticker) => {
                    let still = stickers::still(&sticker).await;
                    still.map(|picture| (picture, Some(sticker.sticker.id)))
                }
            };
            let Some(editor) = weak.upgrade() else { return };
            let canvas = &editor.canvas;
            let Some((picture, file)) = picture else {
                canvas.error_bell();
                return;
            };
            let widget = canvas.size_point();
            canvas.change(|state| {
                let sticker = stickers::placed(picture, file, state.long() * STICKER);
                let middle = state.middle(widget);
                state.add(sticker, middle);
            });
            canvas.grab_focus();
        });
    }
}

fn describe(button: &gtk::Button, label: &str) {
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
}

fn shortcuts(editor: &Rc<Editor>) -> gtk::ShortcutController {
    type Act = fn(&Rc<Editor>);
    let all: [(&str, Act); 5] = [
        ("<Control>z", |editor| editor.step(true)),
        ("<Control><Shift>z|<Control>y", |editor| editor.step(false)),
        ("<Control>d", |editor| {
            editor.canvas.change(State::duplicate);
        }),
        ("<Control>plus|<Control>equal|<Control>KP_Add", |editor| {
            editor.canvas.zoom_by(1.25);
        }),
        ("<Control>minus|<Control>KP_Subtract", |editor| {
            editor.canvas.zoom_by(0.8);
        }),
    ];
    let controller = gtk::ShortcutController::new();
    for (keys, act) in all {
        let weak = Rc::downgrade(editor);
        let action = gtk::CallbackAction::new(move |_, _| {
            if let Some(editor) = weak.upgrade() {
                act(&editor);
            }
            glib::Propagation::Stop
        });
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(keys),
            Some(action),
        ));
    }
    controller
}

fn narrow(editor: &Rc<Editor>, content: &gtk::Box) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        NARROW,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(
        content,
        "orientation",
        Some(&gtk::Orientation::Vertical.to_value()),
    );
    breakpoint.add_setter(&editor.dials.root, "height-request", Some(&200.to_value()));
    let name = |modes: &adw::ToggleGroup, is_narrow: bool| {
        for (index, mode) in Mode::ALL.into_iter().enumerate() {
            if let Some(toggle) = modes.toggle(index as u32) {
                let label = mode.label();
                toggle.set_icon_name(is_narrow.then(|| mode.icon()));
                toggle.set_label((!is_narrow).then_some(label.as_str()));
                toggle.set_tooltip(if is_narrow { &label } else { "" });
            }
        }
    };
    let modes = editor.modes.clone();
    breakpoint.connect_apply(move |_| name(&modes, true));
    let modes = editor.modes.clone();
    breakpoint.connect_unapply(move |_| name(&modes, false));
    breakpoint
}
