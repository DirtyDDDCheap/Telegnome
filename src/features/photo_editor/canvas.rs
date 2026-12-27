//! The picture that is drawn on, with everything that lies on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk::cairo::{self, Matrix};
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{self, gdk, gio, glib, graphene, gsk};

use super::handles::{self, Handle};
use super::model::{Align, Kind, Mark, Point, inverse};
use super::state::{Drag, Place, State, Tool};
use super::{paint, text};
use crate::components::widgets::popup_menu;

const HANDLE: f64 = 5.5;
/// How near the pointer has to be to a handle.
const REACH: f64 = 14.0;
/// Between a mark and the line around it.
const GAP: f64 = 6.0;
/// Of an arrow key, in parts of the picture's long side.
const KEY_STEP: f64 = 0.01;
const KEY_TURN: f64 = std::f64::consts::PI / 36.0;
const KEY_SCALE: f64 = 1.08;
const TYPING_CLASS: &str = "photo-editor-typing";
const ACTIONS: &str = "mark";

struct Drawn {
    marks: Vec<Mark>,
    typed: Option<u32>,
    matrix: Matrix,
    node: Option<gsk::RenderNode>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub state: RefCell<Option<State>>,
        pub pointer: Cell<Option<Point>>,
        /// Where the drag began on the picked picture.
        pub start: Cell<Point>,
        /// The view's place when the picture itself is dragged.
        pub pan: Cell<Option<Point>>,
        pub is_picking: Cell<bool>,
        pub entry: RefCell<Option<gtk::TextView>>,
        /// The steps back there were before the typing.
        pub typing_since: Cell<usize>,
        pub style: gtk::CssProvider,
        pub(super) drawn: RefCell<Option<Drawn>>,
        pub on_changed: RefCell<Option<Rc<dyn Fn()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "GgramPhotoCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {
        fn dispose(&self) {
            if let Some(entry) = self.entry.take() {
                entry.unparent();
            }
        }
    }

    impl WidgetImpl for Canvas {
        fn realize(&self) {
            self.parent_realize();
            gtk::style_context_add_provider_for_display(
                &self.obj().display(),
                &self.style,
                crate::STYLE_PRIORITY,
            );
        }

        fn unrealize(&self) {
            gtk::style_context_remove_provider_for_display(&self.obj().display(), &self.style);
            self.parent_unrealize();
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            self.obj().place_entry();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    pub fn new() -> Self {
        let canvas: Self = glib::Object::builder()
            .property("focusable", true)
            .property("hexpand", true)
            .property("vexpand", true)
            .property("overflow", gtk::Overflow::Hidden)
            .build();
        canvas.update_property(&[
            gtk::accessible::Property::Label(&gettext("Photo")),
            gtk::accessible::Property::Description(&gettext(
                "Page Up and Page Down select what lies on the photo, the arrow keys move it, with Shift they resize it and with Alt they turn it",
            )),
        ]);
        canvas.connect_pointer();
        canvas.connect_zoom();
        canvas.connect_keys();
        canvas.connect_menu();
        canvas
    }

    pub fn show(&self, state: State) {
        self.imp().state.replace(Some(state));
        self.sync();
    }

    /// Called after every change, also of what is selected.
    pub fn connect_changed(&self, on_changed: impl Fn() + 'static) {
        self.imp().on_changed.replace(Some(Rc::new(on_changed)));
    }

    /// `None` until the picture is there.
    pub fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Option<T> {
        self.imp().state.borrow().as_ref().map(read)
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> Option<T> {
        let changed = self.imp().state.borrow_mut().as_mut().map(change);
        self.sync();
        changed
    }

    pub fn size_point(&self) -> Point {
        (f64::from(self.width()), f64::from(self.height()))
    }

    /// The next click takes the color under the pointer.
    pub fn set_picking(&self, is_picking: bool) {
        self.imp().is_picking.set(is_picking);
        self.sync();
    }

    pub fn is_picking(&self) -> bool {
        self.imp().is_picking.get()
    }

    /// Brings the widgets in line with the state.
    fn sync(&self) {
        let is_typing = self.read(|state| state.is_typing && state.selected.is_some());
        let has_entry = self.imp().entry.borrow().is_some();
        match (is_typing == Some(true), has_entry) {
            (true, false) => self.open_entry(),
            (false, true) => self.close_entry(),
            _ => {}
        }
        self.style_entry();
        self.queue_allocate();
        self.queue_draw();
        self.update_cursor();
        let on_changed = self.imp().on_changed.borrow().clone();
        if let Some(on_changed) = on_changed {
            on_changed();
        }
    }

    // Typing

    /// Puts a new text on the picture, or in its middle, and types it.
    pub fn add_text(&self, at: Option<Point>) {
        self.stop_typing();
        let widget = self.size_point();
        let steps = self.read(State::undo_steps).unwrap_or(0);
        self.imp().typing_since.set(steps);
        self.change(|state| {
            let at = at.unwrap_or_else(|| state.middle(widget));
            state.add(state.new_text(), at);
            state.is_typing = true;
        });
    }

    pub fn type_selected(&self) {
        let is_text = self.read(|state| {
            let kind = state.selected_mark().map(|mark| &mark.kind);
            matches!(kind, Some(Kind::Text(_))) && !state.is_typing
        });
        if is_text == Some(true) {
            let steps = self.read(State::undo_steps).unwrap_or(0);
            self.imp().typing_since.set(steps);
            self.change(|state| {
                state.record("");
                state.is_typing = true;
            });
        }
    }

    /// Whether something was being typed.
    pub fn stop_typing(&self) -> bool {
        let is_typing = self.read(|state| state.is_typing) == Some(true);
        if is_typing {
            self.change(|state| state.is_typing = false);
        }
        is_typing
    }

    fn open_entry(&self) {
        let text = self.read(|state| match state.selected_mark().map(|mark| &mark.kind) {
            Some(Kind::Text(text)) => text.text.clone(),
            _ => String::new(),
        });
        let entry = gtk::TextView::builder()
            .css_classes([TYPING_CLASS])
            .wrap_mode(gtk::WrapMode::None)
            .accepts_tab(false)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&gettext("Text"))]);
        let buffer = entry.buffer();
        buffer.set_text(&text.unwrap_or_default());
        buffer.set_enable_undo(false);
        buffer.set_enable_undo(true);
        buffer.select_range(&buffer.start_iter(), &buffer.end_iter());
        let weak = self.downgrade();
        buffer.connect_changed(move |buffer| {
            let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
            if let Some(canvas) = weak.upgrade() {
                canvas.change(|state| {
                    if let Some(Kind::Text(text)) =
                        state.selected_mark_mut().map(|mark| &mut mark.kind)
                    {
                        text.text = typed.into();
                    }
                });
            }
        });
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| {
            let is_end = key == gdk::Key::Escape
                || matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                    && state.contains(gdk::ModifierType::CONTROL_MASK);
            match weak.upgrade() {
                Some(canvas) if is_end => {
                    canvas.stop_typing();
                    canvas.grab_focus();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        entry.add_controller(keys);
        entry.set_parent(self);
        self.imp().entry.replace(Some(entry.clone()));
        self.style_entry();
        entry.grab_focus();
    }

    /// A text that stayed empty goes away, with the steps back it took.
    fn close_entry(&self) {
        let Some(entry) = self.imp().entry.take() else {
            return;
        };
        let had_focus = entry.has_focus();
        entry.unparent();
        if had_focus {
            self.grab_focus();
        }
        let since = self.imp().typing_since.get();
        if let Some(state) = self.imp().state.borrow_mut().as_mut() {
            state.drop_empty_texts();
            state.forget_unchanged(since);
        }
    }

    fn style_entry(&self) {
        let entry = self.imp().entry.borrow().clone();
        let style = self.read(|state| {
            let Some(Kind::Text(it)) = state.selected_mark().map(|mark| &mark.kind) else {
                return None;
            };
            let scale = state.place(self.size_point()).scale;
            let color = text::letters_color(it);
            let css = format!(
                ".{TYPING_CLASS} {{ font-family: \"{}\"; font-size: {:.3}px; font-weight: {}; line-height: normal; color: {color}; caret-color: {color}; }}",
                it.family,
                it.size * scale,
                text::WEIGHT_NUMBER,
            );
            let padding = text::padding(it);
            Some((css, it.align, (padding.0 * scale, padding.1 * scale)))
        });
        let (Some(entry), Some(Some((css, align, padding)))) = (entry, style) else {
            return;
        };
        self.imp().style.load_from_string(&css);
        entry.set_justification(match align {
            Align::Left => gtk::Justification::Left,
            Align::Center => gtk::Justification::Center,
            Align::Right => gtk::Justification::Right,
        });
        entry.set_top_margin(padding.1.round() as i32);
        entry.set_left_margin(padding.0.round() as i32);
        entry.set_right_margin(padding.0.round() as i32);
    }

    /// Over the text it edits, turned like it.
    fn place_entry(&self) {
        let Some(entry) = self.imp().entry.borrow().clone() else {
            return;
        };
        let place = self.read(|state| {
            let mark = state.selected_mark()?;
            let place = state.place(self.size_point());
            Some((mark.clone(), place))
        });
        let Some(Some((mark, place))) = place else {
            return;
        };
        let half = handles::half(&mark);
        // Room for the caret at both ends.
        let wanted = (
            (half.0 * 2.0 * place.scale).ceil() as i32 + 4,
            (half.1 * 2.0 * place.scale).ceil() as i32,
        );
        let width = entry
            .measure(gtk::Orientation::Horizontal, -1)
            .1
            .max(wanted.0);
        let height = entry
            .measure(gtk::Orientation::Vertical, width)
            .0
            .max(wanted.1);
        let matrix = Matrix::multiply(&mark.matrix(), &place.matrix);
        let size = place.scale;
        let transform = gsk::Transform::new().matrix_2d(
            (matrix.xx() / size) as f32,
            (matrix.yx() / size) as f32,
            (matrix.xy() / size) as f32,
            (matrix.yy() / size) as f32,
            matrix.x0() as f32,
            matrix.y0() as f32,
        );
        let start = graphene::Point::new(-width as f32 / 2.0, -height as f32 / 2.0);
        entry.allocate(width, height, -1, Some(transform.translate(&start)));
    }

    // Drawing

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let widget = self.size_point();
        if let Some(state) = self.imp().state.borrow_mut().as_mut() {
            let place = state.place(widget);
            let area = rect(place.area.0, place.area.1);
            snapshot.push_clip(&area);
            snapshot.save();
            let matrix = place.matrix;
            snapshot.transform(Some(&gsk::Transform::new().matrix_2d(
                matrix.xx() as f32,
                matrix.yx() as f32,
                matrix.xy() as f32,
                matrix.yy() as f32,
                matrix.x0() as f32,
                matrix.y0() as f32,
            )));
            let whole = rect((0.0, 0.0), state.size);
            let filter = gsk::ScalingFilter::Trilinear;
            snapshot.append_scaled_texture(&state.picture, filter, &whole);
            if let Some(layer) = state.layer() {
                snapshot.append_scaled_texture(&layer, gsk::ScalingFilter::Linear, &whole);
            }
            snapshot.restore();
            if let Some(node) = self.marks_node(state, &place, &area) {
                snapshot.append_node(node);
            }
            snapshot.pop();
            let cr = snapshot.append_cairo(&rect((0.0, 0.0), widget));
            let _ = self.draw_tools(&cr, state, &place);
        }
        if let Some(entry) = self.imp().entry.borrow().as_ref() {
            self.snapshot_child(entry, snapshot);
        }
    }

    /// Kept while a line is drawn: only the strokes change then.
    fn marks_node(
        &self,
        state: &State,
        place: &Place,
        area: &graphene::Rect,
    ) -> Option<gsk::RenderNode> {
        let marks = &state.edit.marks;
        if marks.is_empty() {
            return None;
        }
        let typed = state.selected.filter(|_| state.is_typing);
        let mut drawn = self.imp().drawn.borrow_mut();
        let is_same = drawn.as_ref().is_some_and(|drawn| {
            drawn.marks == *marks && drawn.typed == typed && drawn.matrix == place.matrix
        });
        if !is_same {
            let snapshot = gtk::Snapshot::new();
            let cr = snapshot.append_cairo(area);
            cr.transform(place.matrix);
            for mark in marks {
                let _ = paint::mark(&cr, mark, Some(mark.id) == typed);
            }
            drop(cr);
            *drawn = Some(Drawn {
                marks: marks.clone(),
                typed,
                matrix: place.matrix,
                node: snapshot.to_node(),
            });
        }
        drawn.as_ref().and_then(|drawn| drawn.node.clone())
    }

    /// What helps while editing and isn't on the picture.
    fn draw_tools(
        &self,
        cr: &cairo::Context,
        state: &mut State,
        place: &Place,
    ) -> Result<(), cairo::Error> {
        let accent = self.accent();
        let (start, size) = place.area;
        cr.set_line_width(1.0);
        let is_moving = matches!(state.drag, Drag::Move { is_moved: true, .. });
        if is_moving {
            paint::set_color(cr, accent);
            if state.snapped.0 {
                cr.move_to(start.0 + size.0 / 2.0, start.1);
                cr.rel_line_to(0.0, size.1);
            }
            if state.snapped.1 {
                cr.move_to(start.0, start.1 + size.1 / 2.0);
                cr.rel_line_to(size.0, 0.0);
            }
            cr.stroke()?;
        }
        if let Some(mark) = state.selected_mark() {
            draw_selection(cr, mark, place, accent)?;
        }
        let Some(at) = self.imp().pointer.get() else {
            return Ok(());
        };
        if self.is_picking() {
            let on = inverse(place.matrix).transform_point(at.0, at.1);
            let color = state.color_at(on);
            cr.arc(at.0, at.1 - 34.0, 18.0, 0.0, std::f64::consts::TAU);
            paint::set_color(cr, color);
            cr.fill_preserve()?;
            outline(cr)?;
        } else if state.tool == Tool::Draw && self.target(state, place, at) == Target::Beside {
            let width = state.stroke_width() * place.scale;
            if width > 5.0 {
                cr.arc(at.0, at.1, width / 2.0, 0.0, std::f64::consts::TAU);
                cr.set_line_width(1.0);
                outline(cr)?;
            }
        }
        Ok(())
    }

    fn accent(&self) -> gdk::RGBA {
        relm4::adw::StyleManager::for_display(&self.display()).accent_color_rgba()
    }

    // Pointer

    fn target(&self, state: &State, place: &Place, at: Point) -> Target {
        if let Some(mark) = state.selected_mark() {
            let matrix = Matrix::multiply(&mark.matrix(), &place.matrix);
            let near = |point: Point| {
                let point = matrix.transform_point(point.0, point.1);
                (point.0 - at.0).hypot(point.1 - at.1)
            };
            let all = handles::all(mark, GAP / place.scale);
            let nearest = all
                .into_iter()
                .map(|(handle, point)| (handle, near(point)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((handle, _)) = nearest.filter(|(_, far)| *far < REACH) {
                return Target::Handle(handle);
            }
        }
        let on = inverse(place.matrix).transform_point(at.0, at.1);
        match state.mark_at(on, place) {
            // A line may begin on a mark; a click selects it.
            Some(mark) if state.tool != Tool::Draw || state.selected == Some(mark.id) => {
                Target::Mark(mark.id)
            }
            _ => Target::Beside,
        }
    }

    fn update_cursor(&self) {
        let widget = self.size_point();
        let name = self.imp().pointer.get().and_then(|at| {
            self.read(|state| {
                let place = state.place(widget);
                if self.is_picking() {
                    return "crosshair";
                }
                match self.target(state, &place, at) {
                    Target::Handle(Handle::Turn | Handle::TurnAndScale) => "grab",
                    Target::Handle(_) => "pointer",
                    Target::Mark(_) => "move",
                    Target::Beside => match state.tool {
                        Tool::Draw => "crosshair",
                        Tool::Text => "text",
                        Tool::Select => "default",
                    },
                }
            })
        });
        self.set_cursor_from_name(name);
    }

    fn connect_pointer(&self) {
        let motion = gtk::EventControllerMotion::new();
        let weak = self.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(canvas) = weak.upgrade() {
                canvas.imp().pointer.set(Some((x, y)));
                canvas.update_cursor();
                canvas.queue_draw();
            }
        });
        let weak = self.downgrade();
        motion.connect_leave(move |_| {
            if let Some(canvas) = weak.upgrade() {
                canvas.imp().pointer.set(None);
                canvas.queue_draw();
            }
        });
        self.add_controller(motion);

        let drag = gtk::GestureDrag::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        let weak = self.downgrade();
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(canvas) = weak.upgrade() {
                canvas.press((x, y));
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |gesture, x, y| {
            if let (Some(canvas), Some(start)) = (weak.upgrade(), gesture.start_point()) {
                canvas.drag_to((start.0 + x, start.1 + y), (x, y));
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |_, x, y| {
            if let Some(canvas) = weak.upgrade() {
                canvas.release(x.hypot(y) < 4.0);
            }
        });
        // Longer than a pause at the start of a stroke.
        let hold = gtk::GestureLongPress::builder().delay_factor(2.0).build();
        let weak = self.downgrade();
        hold.connect_pressed(move |_, _, _| {
            if let Some(canvas) = weak.upgrade() {
                canvas.change(State::fill);
            }
        });
        self.add_controller(drag.clone());
        self.add_controller(hold.clone());
        hold.group_with(&drag);
    }

    fn press(&self, at: Point) {
        self.grab_focus();
        let widget = self.size_point();
        let Some(place) = self.read(|state| state.place(widget)) else {
            return;
        };
        let on = inverse(place.matrix).transform_point(at.0, at.1);
        self.imp().start.set(on);
        if self.is_picking() {
            self.imp().is_picking.set(false);
            self.change(|state| {
                let color = state.color_at(on);
                state.set_color(color);
            });
            return;
        }
        let target = self.read(|state| self.target(state, &place, at));
        let was_typing = match target {
            Some(Target::Handle(_)) => false,
            _ => self.stop_typing(),
        };
        match target {
            Some(Target::Handle(handle)) => {
                self.change(|state| {
                    if let Some(mark) = state.selected_mark().cloned() {
                        state.record("");
                        state.drag = Drag::Handle(handle, mark);
                    }
                });
            }
            Some(Target::Mark(id)) => {
                self.change(|state| {
                    let was_selected = state.selected == Some(id);
                    state.selected = Some(id);
                    if let Some(original) = state.selected_mark().cloned() {
                        state.drag = Drag::Move {
                            original,
                            was_selected,
                            is_moved: false,
                        };
                    }
                });
            }
            Some(Target::Beside) => {
                let had_selection = self.read(|state| state.selected.is_some()) == Some(true);
                let tool = self.read(|state| state.tool);
                if had_selection {
                    self.change(State::deselect);
                }
                match tool {
                    Some(Tool::Text) if !had_selection && !was_typing => self.add_text(Some(on)),
                    Some(Tool::Draw) => {
                        self.change(|state| state.begin_stroke(on));
                    }
                    _ => {
                        self.imp().pan.set(self.read(|state| state.pan));
                    }
                }
            }
            None => {}
        }
    }

    fn drag_to(&self, to: Point, by: Point) {
        self.imp().pointer.set(Some(to));
        let widget = self.size_point();
        let (start, pan) = (self.imp().start.get(), self.imp().pan.get());
        self.change(|state| {
            let place = state.place(widget);
            let on = inverse(place.matrix).transform_point(to.0, to.1);
            match (&state.drag, pan) {
                (Drag::Stroke(_), _) => state.extend_stroke(on, &place),
                (Drag::Move { .. } | Drag::Handle(..), _) => state.drag_mark(start, on, &place),
                (Drag::None, Some(pan)) => {
                    state.pan = (pan.0 + by.0, pan.1 + by.1);
                    state.limit_pan(widget);
                }
                (Drag::None, None) => {}
            }
        });
    }

    fn release(&self, is_click: bool) {
        self.imp().pan.set(None);
        let (widget, start) = (self.size_point(), self.imp().start.get());
        let types = self.change(|state| {
            state.snapped = (false, false);
            match &state.drag {
                Drag::Stroke(_) => {
                    let place = state.place(widget);
                    let clicked = state.mark_at(start, &place).map(|mark| mark.id);
                    match clicked.filter(|_| is_click) {
                        Some(id) => {
                            state.drop_stroke();
                            state.selected = Some(id);
                        }
                        None => state.end_stroke(),
                    }
                    false
                }
                Drag::Move {
                    was_selected,
                    is_moved,
                    ..
                } => {
                    let types = *was_selected && !is_moved;
                    state.drag = Drag::None;
                    types
                }
                Drag::Handle(..) => {
                    state.drag = Drag::None;
                    false
                }
                Drag::None => false,
            }
        });
        if types == Some(true) {
            self.type_selected();
        }
    }

    fn connect_zoom(&self) {
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let weak = self.downgrade();
        scroll.connect_scroll(move |scroll, x, y| {
            let Some(canvas) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let widget = canvas.size_point();
            let is_zoom = scroll
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let step = match scroll.unit() {
                gdk::ScrollUnit::Surface => 1.0,
                _ => 50.0,
            };
            let at = canvas.imp().pointer.get();
            canvas.change(|state| {
                if is_zoom {
                    let middle = (widget.0 / 2.0, widget.1 / 2.0);
                    let by = (-y * step / 300.0).exp();
                    state.zoom_to(state.zoom * by, at.unwrap_or(middle), widget);
                } else {
                    state.pan = (state.pan.0 - x * step, state.pan.1 - y * step);
                    state.limit_pan(widget);
                }
            });
            glib::Propagation::Stop
        });
        self.add_controller(scroll);

        let pinch = gtk::GestureZoom::new();
        let first = Rc::new(Cell::new(1.0));
        let (weak, zoom) = (self.downgrade(), first.clone());
        pinch.connect_begin(move |_, _| {
            if let Some(canvas) = weak.upgrade() {
                // The first finger began a line.
                canvas.change(State::drop_stroke);
                zoom.set(canvas.read(|state| state.zoom).unwrap_or(1.0));
            }
        });
        let weak = self.downgrade();
        pinch.connect_scale_changed(move |pinch, scale| {
            if let (Some(canvas), Some(at)) = (weak.upgrade(), pinch.bounding_box_center()) {
                let widget = canvas.size_point();
                canvas.change(|state| state.zoom_to(first.get() * scale, at, widget));
            }
        });
        self.add_controller(pinch);
    }

    pub fn zoom_by(&self, by: f64) {
        let widget = self.size_point();
        let middle = (widget.0 / 2.0, widget.1 / 2.0);
        self.change(|state| state.zoom_to(state.zoom * by, middle, widget));
    }

    // Keyboard

    fn connect_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, state| match weak.upgrade() {
            Some(canvas) => canvas.key(key, state).into(),
            None => glib::Propagation::Proceed,
        });
        self.add_controller(keys);
    }

    fn key(&self, key: gdk::Key, state: gdk::ModifierType) -> bool {
        let is_typing = self.read(|state| state.is_typing) == Some(true);
        if is_typing || state.contains(gdk::ModifierType::CONTROL_MASK) {
            return false;
        }
        let has_mark = self.read(|state| state.selected.is_some()) == Some(true);
        let is_text_tool = self.read(|state| state.tool == Tool::Text) == Some(true);
        match key {
            gdk::Key::Escape if self.is_picking() => self.set_picking(false),
            gdk::Key::Escape if has_mark => {
                self.change(State::deselect);
            }
            gdk::Key::Delete | gdk::Key::BackSpace if has_mark => {
                self.change(State::delete);
            }
            gdk::Key::Return | gdk::Key::KP_Enter if has_mark => self.type_selected(),
            gdk::Key::Return | gdk::Key::KP_Enter if is_text_tool => self.add_text(None),
            gdk::Key::Page_Up | gdk::Key::Page_Down => {
                self.change(|state| state.select_next(key == gdk::Key::Page_Up));
            }
            gdk::Key::Left | gdk::Key::Right | gdk::Key::Up | gdk::Key::Down if has_mark => {
                self.nudge(key, state);
            }
            _ => return false,
        }
        true
    }

    fn nudge(&self, key: gdk::Key, modifiers: gdk::ModifierType) {
        let widget = self.size_point();
        let (x, y) = match key {
            gdk::Key::Left => (-1.0, 0.0),
            gdk::Key::Right => (1.0, 0.0),
            gdk::Key::Up => (0.0, -1.0),
            _ => (0.0, 1.0),
        };
        let grows = matches!(key, gdk::Key::Right | gdk::Key::Up);
        self.change(|state| {
            let step = state.long() * KEY_STEP;
            let mut to_picture = inverse(state.place(widget).matrix);
            to_picture.scale(state.place(widget).scale, state.place(widget).scale);
            state.record("nudge");
            let Some(mark) = state.selected_mark_mut() else {
                return;
            };
            if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                mark.scale(if grows { KEY_SCALE } else { 1.0 / KEY_SCALE });
            } else if modifiers.contains(gdk::ModifierType::ALT_MASK) {
                mark.angle += if grows { KEY_TURN } else { -KEY_TURN };
            } else {
                let by = to_picture.transform_distance(x * step, y * step);
                mark.center = (mark.center.0 + by.0, mark.center.1 + by.1);
            }
        });
    }

    // Menu

    fn connect_menu(&self) {
        let actions = gio::SimpleActionGroup::new();
        type Act = fn(&Canvas);
        let all: [(&str, Act); 6] = [
            ("edit", Self::type_selected),
            ("style", |canvas| {
                canvas.change(State::next_style);
            }),
            ("flip", |canvas| {
                canvas.change(State::flip);
            }),
            ("duplicate", |canvas| {
                canvas.change(State::duplicate);
            }),
            ("raise", |canvas| {
                canvas.change(State::raise);
            }),
            ("delete", |canvas| {
                canvas.change(State::delete);
            }),
        ];
        for (name, act) in all {
            let action = gio::SimpleAction::new(name, None);
            let weak = self.downgrade();
            action.connect_activate(move |_, _| {
                if let Some(canvas) = weak.upgrade() {
                    act(&canvas);
                }
            });
            actions.add_action(&action);
        }
        self.insert_action_group(ACTIONS, Some(&actions));

        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        let weak = self.downgrade();
        click.connect_pressed(move |_, _, x, y| {
            if let Some(canvas) = weak.upgrade() {
                let widget = canvas.size_point();
                canvas.stop_typing();
                canvas.change(|state| {
                    let place = state.place(widget);
                    let on = inverse(place.matrix).transform_point(x, y);
                    let id = state.mark_at(on, &place).map(|mark| mark.id);
                    state.selected = id;
                });
                canvas.open_menu(x, y);
            }
        });
        self.add_controller(click);

        let shortcut = gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"),
            Some(gtk::CallbackAction::new(|widget, _| {
                let Some(canvas) = widget.downcast_ref::<Canvas>() else {
                    return glib::Propagation::Proceed;
                };
                let widget = canvas.size_point();
                let at = canvas.read(|state| {
                    let center = state.selected_mark()?.center;
                    let matrix = state.place(widget).matrix;
                    Some(matrix.transform_point(center.0, center.1))
                });
                if let Some(Some((x, y))) = at {
                    canvas.open_menu(x, y);
                }
                glib::Propagation::Stop
            })),
        );
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.add_shortcut(shortcut);
        self.add_controller(shortcuts);
    }

    fn open_menu(&self, x: f64, y: f64) {
        let kind = self.read(|state| state.selected_mark().map(|mark| mark.kind.clone()));
        let Some(Some(kind)) = kind else { return };
        let menu = gio::Menu::new();
        let add = |label: String, action: &str| {
            menu.append(Some(&label), Some(&format!("{ACTIONS}.{action}")));
        };
        match &kind {
            Kind::Text(_) => {
                add(gettext("Edit"), "edit");
                add(gettext("Change Style"), "style");
            }
            Kind::Shape(shape) if shape.is_filled => add(gettext("Show as Outline"), "style"),
            Kind::Shape(_) => add(gettext("Fill"), "style"),
            Kind::Arrow(_) => add(gettext("Change Style"), "style"),
            Kind::Sticker(_) => {}
        }
        if matches!(kind, Kind::Sticker(_) | Kind::Shape(_)) {
            add(gettext("Flip"), "flip");
        }
        add(gettext("Duplicate"), "duplicate");
        add(gettext("Move Forward"), "raise");
        add(gettext("Delete"), "delete");
        popup_menu(Some(self.upcast_ref()), &menu, x, y, &|_| {});
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Handle(Handle),
    Mark(u32),
    Beside,
}

fn rect(start: Point, size: Point) -> graphene::Rect {
    graphene::Rect::new(start.0 as f32, start.1 as f32, size.0 as f32, size.1 as f32)
}

/// Seen on light and dark pictures.
fn outline(cr: &cairo::Context) -> Result<(), cairo::Error> {
    cr.set_line_width(3.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
    cr.stroke_preserve()?;
    cr.set_line_width(1.5);
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.stroke()
}

fn draw_selection(
    cr: &cairo::Context,
    mark: &Mark,
    place: &Place,
    accent: gdk::RGBA,
) -> Result<(), cairo::Error> {
    let matrix = Matrix::multiply(&mark.matrix(), &place.matrix);
    let at = |point: Point| matrix.transform_point(point.0, point.1);
    let gap = GAP / place.scale;
    let handles = handles::all(mark, gap);
    if !matches!(mark.kind, Kind::Arrow(_)) {
        let own = match mark.kind {
            Kind::Shape(_) => 0.0,
            _ => gap,
        };
        let half = handles::half(mark);
        let (x, y) = (half.0 + own, half.1 + own);
        for corner in [(-x, -y), (x, -y), (x, y), (-x, y)] {
            let corner = at(corner);
            cr.line_to(corner.0, corner.1);
        }
        cr.close_path();
        outline(cr)?;
    }
    for (_, point) in handles {
        let point = at(point);
        cr.new_sub_path();
        cr.arc(point.0, point.1, HANDLE, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.fill_preserve()?;
        cr.set_line_width(2.0);
        paint::set_color(cr, accent);
        cr.stroke()?;
    }
    Ok(())
}
