//! One graph: its lines or bars, what the pointer is on, the shown part and the names.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::{cairo, gdk, glib, pango};

use super::graph::{Color, DAY, Graph, Kind};
use super::paint::{Scene, set_color};
use super::scale::Window;
use super::strip::Strip;
use crate::libs::format;

const HEIGHT: i32 = 220;
/// Room for a dot on the highest value.
const TOP: f64 = 8.0;
/// Room for the days below the graph.
const BOTTOM: f64 = 20.0;
const LINE: f64 = 2.0;
const TEXT_SIZE: i32 = 11;
/// The days below the graph are at least this far from each other.
const LABEL_WIDTH: f64 = 76.0;
const KEY: f64 = 10.0;
const TIP_GAP: i32 = 12;

pub struct Chart {
    pub root: gtk::Box,
    /// "1 Nov – 28 Dec", for the title above.
    pub period: gtk::Label,
    plot: gtk::DrawingArea,
    tip: gtk::Box,
    names: adw::WrapBox,
    strip: Rc<Strip>,
    shown: RefCell<Option<Shown>>,
    window: Cell<Window>,
    pointed: Cell<Option<usize>>,
    /// Asks for the hours of a day.
    on_detail: RefCell<Option<OnDetail>>,
}

type OnDetail = Box<dyn Fn(i64)>;

#[derive(Clone)]
struct Shown {
    graph: Rc<Graph>,
    is_shown: Vec<bool>,
}

impl Chart {
    pub fn new() -> Rc<Self> {
        let plot = gtk::DrawingArea::builder()
            .content_height(HEIGHT)
            .hexpand(true)
            .focusable(true)
            .css_classes(["chart-plot"])
            .build();
        let tip = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .css_classes(["chart-tip"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .can_target(false)
            .visible(false)
            .build();
        let overlay = gtk::Overlay::builder().child(&plot).build();
        overlay.add_overlay(&tip);
        let names = adw::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.append(&overlay);

        let chart = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let weak = weak.clone();
            let strip = Strip::new(move |window| {
                if let Some(chart) = weak.upgrade() {
                    chart.set_window(window);
                }
            });
            Self {
                root,
                period: gtk::Label::builder()
                    .css_classes(["caption", "dim-label", "numeric"])
                    .build(),
                plot,
                tip,
                names,
                strip,
                shown: RefCell::default(),
                window: Cell::new(Window::WHOLE),
                pointed: Cell::default(),
                on_detail: RefCell::default(),
            }
        });
        chart.root.append(&chart.strip.root);
        chart.root.append(&chart.names);
        let weak = Rc::downgrade(&chart);
        chart.plot.set_draw_func(move |area, cr, width, height| {
            if let Some(chart) = weak.upgrade() {
                chart.draw(area, cr, f64::from(width), f64::from(height));
            }
        });
        chart.connect_pointer();
        chart.connect_keys();
        chart
    }

    /// A click on a value of the graph asks for the hours of its day.
    pub fn connect_detail(&self, on_detail: impl Fn(i64) + 'static) {
        self.on_detail.replace(Some(Box::new(on_detail)));
    }

    pub fn show(self: &Rc<Self>, title: &str, graph: Rc<Graph>, window: Window) {
        self.plot
            .update_property(&[gtk::accessible::Property::Label(title)]);
        let is_shown = vec![true; graph.series.len()];
        self.shown.replace(Some(Shown { graph, is_shown }));
        self.fill_names();
        self.point_at(None);
        self.set_window(window);
        self.update_strip();
    }

    pub fn window(&self) -> Window {
        self.window.get()
    }

    pub fn graph(&self) -> Option<Rc<Graph>> {
        self.shown().map(|shown| shown.graph)
    }

    fn shown(&self) -> Option<Shown> {
        self.shown.borrow().clone()
    }

    fn set_window(&self, window: Window) {
        self.window.set(window);
        self.point_at(None);
        self.plot.queue_draw();
        let Some(Shown { graph, .. }) = self.shown() else {
            return;
        };
        let (start, span) = (graph.start(), graph.span() as f64);
        let at = |share: f64| start + (share * span) as i64;
        // A bar's end is the start of the next one.
        let last = (at(window.end) - graph.width_of_value().min(1)).max(at(window.start));
        let text = match (graph.kind, graph.is_by_day()) {
            (Kind::Hours, _) => String::new(),
            _ => period(at(window.start), last),
        };
        self.period.set_label(&text);
    }

    fn update_strip(&self) {
        if let Some(Shown { graph, is_shown }) = self.shown() {
            self.strip.show(&graph, &is_shown, self.window.get());
        }
    }

    /// The names switch their lines on and off; one always stays.
    fn fill_names(self: &Rc<Self>) {
        while let Some(child) = self.names.first_child() {
            self.names.remove(&child);
        }
        let Some(Shown { graph, .. }) = self.shown() else {
            return;
        };
        self.names.set_visible(graph.series.len() > 1);
        if graph.series.len() < 2 {
            return;
        }
        for (i, series) in graph.series.iter().enumerate() {
            let button = gtk::ToggleButton::builder()
                .active(true)
                .css_classes(["chart-name", "pill"])
                .build();
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            content.append(&key(series.color, Some(&button)));
            content.append(&gtk::Label::new(Some(&series.name)));
            button.set_child(Some(&content));
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |button| {
                let Some(chart) = weak.upgrade() else {
                    return;
                };
                if !chart.set_shown(i, button.is_active()) {
                    button.set_active(true);
                }
            });
            self.names.append(&button);
        }
    }

    fn set_shown(&self, series: usize, is_shown: bool) -> bool {
        {
            let mut shown = self.shown.borrow_mut();
            let Some(shown) = &mut *shown else {
                return true;
            };
            let is_last = !is_shown && shown.is_shown.iter().filter(|it| **it).count() < 2;
            if is_last && shown.is_shown[series] {
                return false;
            }
            shown.is_shown[series] = is_shown;
        }
        self.point_at(None);
        self.plot.queue_draw();
        self.update_strip();
        true
    }

    fn connect_pointer(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, _| {
            if let Some(chart) = weak.upgrade() {
                chart.point_at(chart.index_at(x));
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(chart) = weak.upgrade() {
                chart.point_at(None);
            }
        });
        self.plot.add_controller(motion);

        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, _, x, _| {
            if let Some(chart) = weak.upgrade() {
                chart.point_at(chart.index_at(x));
                chart.ask_detail();
            }
        });
        self.plot.add_controller(click);
    }

    /// The arrows go from value to value, Enter opens the day.
    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(chart) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let by = match key {
                gdk::Key::Left => -1,
                gdk::Key::Right => 1,
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    chart.ask_detail();
                    return glib::Propagation::Stop;
                }
                _ => return glib::Propagation::Proceed,
            };
            if let Some(Shown { graph, .. }) = chart.shown() {
                let visible = graph.visible(chart.window.get());
                let to = match chart.pointed.get() {
                    Some(index) => index.saturating_add_signed(by),
                    None => *visible.end(),
                };
                chart.point_at(Some(to.clamp(*visible.start(), *visible.end())));
            }
            glib::Propagation::Stop
        });
        self.plot.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(chart) = weak.upgrade() {
                chart.point_at(None);
            }
        });
        self.plot.add_controller(focus);
    }

    fn ask_detail(&self) {
        let moment = self
            .shown()
            .zip(self.pointed.get())
            .map(|(shown, index)| shown.graph.moments[index]);
        if let (Some(moment), Some(on_detail)) = (moment, &*self.on_detail.borrow()) {
            on_detail(moment);
        }
    }

    fn index_at(&self, x: f64) -> Option<usize> {
        let Shown { graph, .. } = self.shown()?;
        let window = self.window.get();
        let share = window.start + x / f64::from(self.plot.width().max(1)) * window.length();
        let visible = graph.visible(window);
        Some(
            graph
                .index_at(share)
                .clamp(*visible.start(), *visible.end()),
        )
    }

    fn point_at(&self, index: Option<usize>) {
        if self.pointed.replace(index) == index {
            return;
        }
        self.plot.queue_draw();
        self.tip.set_visible(index.is_some());
        let (Some(index), Some(shown)) = (index, self.shown()) else {
            return;
        };
        self.fill_tip(&shown, index);
        self.place_tip(&shown.graph, index);
    }

    fn fill_tip(&self, Shown { graph, is_shown }: &Shown, index: usize) {
        while let Some(child) = self.tip.first_child() {
            self.tip.remove(&child);
        }
        let label = |text: &str, class: &str| {
            gtk::Label::builder()
                .label(text)
                .css_classes([class])
                .xalign(0.0)
                .build()
        };
        let title = moment_text(graph, graph.moments[index]);
        self.tip.append(&label(&title, "caption-heading"));

        let total = graph.total(index, is_shown);
        let row = |color: Option<Color>, name: &str, value: String| {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            if let Some(color) = color {
                row.append(&key(color, None));
            }
            let name = label(name, "caption");
            name.set_hexpand(true);
            row.append(&name);
            let value = label(&value, "caption-heading");
            value.add_css_class("numeric");
            value.set_margin_start(12);
            row.append(&value);
            self.tip.append(&row);
        };
        for (_, series) in graph.shown(is_shown) {
            let value = series.values[index];
            // A bar has room for many kinds, most of them empty.
            if value == 0.0 && graph.kind == Kind::Bars && total > 0.0 {
                continue;
            }
            let text = match graph.kind {
                Kind::Shares if total > 0.0 => format!("{:.1}%", value / total * 100.0),
                _ => format::grouped(value as i32),
            };
            row(Some(series.color), &series.name, text);
        }
        if graph.kind == Kind::Bars && graph.series.len() > 1 {
            row(None, &gettext("Total"), format::grouped(total as i32));
        }
    }

    /// Beside the pointed value, on the side with more room.
    fn place_tip(&self, graph: &Graph, index: usize) {
        let window = self.window.get();
        let share = graph.share_of(graph.moments[index]);
        let width = self.plot.width();
        let at = |share: f64| {
            ((share - window.start) / window.length() * f64::from(width)).round() as i32
        };
        let left = at(share);
        let right = at(share + graph.width_of_value() as f64 / graph.span() as f64);
        let (_, tip_width, _, _) = self.tip.measure(gtk::Orientation::Horizontal, -1);
        let start = if (left + right) / 2 < width / 2 {
            right + TIP_GAP
        } else {
            left - TIP_GAP - tip_width
        };
        self.tip
            .set_margin_start(start.clamp(0, (width - tip_width).max(0)));
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &cairo::Context, width: f64, height: f64) {
        let Some(Shown { graph, is_shown }) = self.shown() else {
            return;
        };
        let window = self.window.get();
        let axes = graph.axes(window, &is_shown);
        let scene = Scene {
            graph: &graph,
            is_shown: &is_shown,
            window,
            axes: &axes,
            width,
            top: TOP,
            height: height - TOP - BOTTOM,
            line_width: LINE,
        };
        let color = area.color();
        let ink = Color {
            red: color.red().into(),
            green: color.green().into(),
            blue: color.blue().into(),
        };

        // Bars and shares fill the graph: their lines and numbers lie on top.
        let is_filled = matches!(graph.kind, Kind::Bars | Kind::Shares);
        if !is_filled {
            grid(cr, &scene, ink);
        }
        let _ = cr.save();
        cr.rectangle(0.0, 0.0, width, height);
        cr.clip();
        scene.paint(cr);
        if let Some(index) = self.pointed.get() {
            scene.mark(cr, index, ink);
        }
        let _ = cr.restore();
        if is_filled {
            grid(cr, &scene, ink);
        }
        self.numbers(cr, &scene, ink);
        self.days(cr, &scene, ink);
    }

    /// The numbers on the lines; each of a pair has its own, in its color.
    fn numbers(&self, cr: &cairo::Context, scene: &Scene, ink: Color) {
        let is_pair = scene.graph.kind == Kind::Pair && scene.graph.series.len() == 2;
        let sides = if is_pair { 0..2 } else { 0..1 };
        for side in sides.filter(|&side| !is_pair || scene.is_shown[side]) {
            let axis = scene.axes[side];
            let color = if is_pair {
                scene.graph.series[side].color
            } else {
                ink
            };
            for mark in axis.marks() {
                let text = match scene.graph.kind {
                    Kind::Shares => format!("{mark}%"),
                    _ => axis.label(mark),
                };
                let layout = self.layout(&text);
                let (text_width, text_height) = layout.pixel_size();
                let x = match side {
                    0 => 0.0,
                    _ => scene.width - f64::from(text_width),
                };
                let y = scene.y_of(axis.share(mark)) - f64::from(text_height) - 1.0;
                write(cr, &layout, x, y, color, if is_pair { 1.0 } else { 0.65 });
            }
        }
    }

    fn days(&self, cr: &cairo::Context, scene: &Scene, ink: Color) {
        let graph = scene.graph;
        let visible = graph.visible(scene.window);
        let count = (visible.end() - visible.start() + 1) as f64;
        let room = (scene.width / LABEL_WIDTH).max(1.0);
        // Always the same days while the frame moves: every second, fourth, eighth…
        let every = ((count / room).ceil() as usize).next_power_of_two();
        let middle = graph.width_of_value() / 2;
        for i in visible.filter(|i| i.is_multiple_of(every)) {
            let layout = self.layout(&axis_text(graph, graph.moments[i]));
            let (width, height) = layout.pixel_size();
            let x = scene.x_of(graph.moments[i] + middle) - f64::from(width) / 2.0;
            let is_inside = x > -f64::from(width) / 2.0 && x < scene.width - f64::from(width) / 2.0;
            if is_inside {
                let x = x.clamp(0.0, (scene.width - f64::from(width)).max(0.0));
                let y = scene.top + scene.height + (BOTTOM - f64::from(height)) / 2.0 + 2.0;
                write(cr, &layout, x, y, ink, 0.65);
            }
        }
    }

    fn layout(&self, text: &str) -> pango::Layout {
        let layout = self.plot.create_pango_layout(Some(text));
        let size = pango::AttrSize::new_size_absolute(TEXT_SIZE * pango::SCALE);
        let attributes = pango::AttrList::new();
        attributes.insert(size);
        layout.set_attributes(Some(&attributes));
        layout
    }
}

fn grid(cr: &cairo::Context, scene: &Scene, ink: Color) {
    set_color(cr, ink, 0.12);
    cr.set_line_width(1.0);
    for mark in scene.axes[0].marks() {
        let y = scene.y_of(scene.axes[0].share(mark)).round() - 0.5;
        cr.move_to(0.0, y);
        cr.line_to(scene.width, y);
    }
    let _ = cr.stroke();
}

fn write(cr: &cairo::Context, layout: &pango::Layout, x: f64, y: f64, color: Color, alpha: f64) {
    set_color(cr, color, alpha);
    cr.move_to(x, y);
    pangocairo::functions::show_layout(cr, layout);
}

/// The dot with the color of a line; a ring while its button is off.
fn key(color: Color, button: Option<&gtk::ToggleButton>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(KEY as i32)
        .content_height(KEY as i32)
        .valign(gtk::Align::Center)
        .build();
    let weak = button.map(|button| button.downgrade());
    area.set_draw_func(move |_, cr, width, height| {
        let is_on = weak
            .as_ref()
            .and_then(|button| button.upgrade())
            .is_none_or(|button| button.is_active());
        let (x, y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        set_color(cr, color, 1.0);
        cr.set_line_width(LINE);
        cr.arc(x, y, KEY / 2.0 - 1.0, 0.0, std::f64::consts::TAU);
        if is_on {
            let _ = cr.fill_preserve();
        }
        let _ = cr.stroke();
    });
    if let Some(button) = button {
        let weak = area.downgrade();
        button.connect_toggled(move |_| {
            if let Some(area) = weak.upgrade() {
                area.queue_draw();
            }
        });
    }
    area
}

fn axis_text(graph: &Graph, moment: i64) -> String {
    let is_new_day = graph.kind != Kind::Hours && moment % DAY == 0 && graph.span() > DAY;
    if graph.is_by_day() || is_new_day {
        format::utc_day(moment / 1000)
    } else {
        format::utc_time(moment / 1000)
    }
}

/// "12 Nov", "12 Nov, 14:00", or "14:00" for the hours of any day.
fn moment_text(graph: &Graph, moment: i64) -> String {
    let (day, time) = (
        format::utc_day(moment / 1000),
        format::utc_time(moment / 1000),
    );
    match graph.kind {
        Kind::Hours => time,
        _ if graph.is_by_day() => day,
        _ => format!("{day}, {time}"),
    }
}

fn period(from: i64, to: i64) -> String {
    let (from, to) = (format::utc_day(from / 1000), format::utc_day(to / 1000));
    if from == to {
        from
    } else {
        format!("{from} – {to}")
    }
}
