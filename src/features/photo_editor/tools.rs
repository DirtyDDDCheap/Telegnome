//! The row of tools below the picture. Which of them show depends on the mode.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk::{self, gdk, gio, glib, pango};

use super::Mode;
use super::canvas::Canvas;
use super::model::{Align, Form, Kind, Pen};
use super::state::State;
use super::text;
use crate::components::widgets::confirm;

const SWATCH: i32 = 22;
const SIZE_WIDTH: i32 = 140;
const ACTIONS: &str = "photo-editor";

pub struct Tools {
    pub root: adw::WrapBox,
    canvas: Canvas,
    pens: adw::ToggleGroup,
    shapes: gtk::MenuButton,
    add_text: gtk::Button,
    fonts: gtk::DropDown,
    families: Vec<String>,
    align: gtk::Button,
    pub add_sticker: gtk::MenuButton,
    style: gtk::Button,
    colors: gtk::Box,
    swatches: Vec<(gdk::RGBA, gtk::ToggleButton)>,
    custom: gtk::ColorDialogButton,
    picker: gtk::ToggleButton,
    size: gtk::Scale,
    clear: gtk::Button,
}

impl Tools {
    pub fn new(canvas: &Canvas) -> Rc<Self> {
        let families = text::families();
        let names: Vec<&str> = families.iter().map(String::as_str).collect();
        let fonts = gtk::DropDown::from_strings(&names);
        fonts.set_factory(Some(&font_factory()));
        describe(&fonts, &gettext("Font"));

        let custom = gtk::ColorDialogButton::new(Some(
            gtk::ColorDialog::builder().with_alpha(false).build(),
        ));
        custom.add_css_class("custom-color");
        custom.set_valign(gtk::Align::Center);
        // GTK's own swatch is wide.
        if let Some(inner) = custom.first_child().and_then(|button| button.first_child()) {
            inner.set_size_request(SWATCH, SWATCH);
        }
        describe(&custom, &gettext("Another Color"));
        let picker = gtk::ToggleButton::builder()
            .icon_name("color-select-symbolic")
            .css_classes(["flat", "circular"])
            .build();
        describe(&picker, &gettext("Pick a Color from the Photo"));
        let size = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.02);
        size.set_width_request(SIZE_WIDTH);
        size.set_valign(gtk::Align::Center);
        size.update_property(&[gtk::accessible::Property::Label(&gettext("Size"))]);
        size.set_tooltip_text(Some(&gettext("Size")));

        let add_text = gtk::Button::builder().label(gettext("Add Text")).build();
        let shapes = gtk::MenuButton::builder()
            .icon_name("ggram-shapes-symbolic")
            .css_classes(["flat", "circular"])
            .direction(gtk::ArrowType::Up)
            .build();
        describe(&shapes, &gettext("Shapes"));

        let tools = Rc::new(Self {
            root: adw::WrapBox::builder()
                .child_spacing(12)
                .line_spacing(6)
                .align(0.5)
                .margin_top(8)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .build(),
            canvas: canvas.clone(),
            pens: pen_group(),
            shapes,
            add_text,
            fonts,
            families,
            align: icon_button("format-justify-center-symbolic", &gettext("Text Alignment")),
            add_sticker: gtk::MenuButton::builder()
                .label(gettext("Add Sticker or Emoji"))
                .direction(gtk::ArrowType::Up)
                .always_show_arrow(false)
                .build(),
            style: icon_button("ggram-text-box-symbolic", &gettext("Change Style")),
            colors: gtk::Box::new(gtk::Orientation::Horizontal, 2),
            swatches: colors()
                .into_iter()
                .map(|(name, color)| (color, swatch(&name, color)))
                .collect(),
            custom,
            picker,
            size,
            clear: icon_button("ggram-delete-symbolic", &gettext("Clear All")),
        });
        for (_, swatch) in &tools.swatches {
            tools.colors.append(swatch);
        }
        tools.colors.append(&tools.custom);
        tools.colors.append(&tools.picker);
        let widgets: [&gtk::Widget; 10] = [
            tools.pens.upcast_ref(),
            tools.shapes.upcast_ref(),
            tools.add_text.upcast_ref(),
            tools.fonts.upcast_ref(),
            tools.align.upcast_ref(),
            tools.add_sticker.upcast_ref(),
            tools.style.upcast_ref(),
            tools.colors.upcast_ref(),
            tools.size.upcast_ref(),
            tools.clear.upcast_ref(),
        ];
        for widget in widgets {
            tools.root.append(widget);
        }
        tools.add_shapes();
        tools.connect();
        tools
    }

    fn add_shapes(&self) {
        let menu = gio::Menu::new();
        let actions = gio::SimpleActionGroup::new();
        let tail = Form::Bubble((0.0, 0.0));
        let shapes = [
            ("rectangle", gettext("Rectangle"), Some(Form::Rectangle)),
            ("ellipse", gettext("Ellipse"), Some(Form::Ellipse)),
            ("bubble", gettext("Bubble"), Some(tail)),
            ("star", gettext("Star"), Some(Form::Star)),
            ("arrow", gettext("Arrow"), None),
        ];
        for (name, label, form) in shapes {
            menu.append(Some(&label), Some(&format!("{ACTIONS}.{name}")));
            let action = gio::SimpleAction::new(name, None);
            let canvas = self.canvas.clone();
            action.connect_activate(move |_, _| {
                let widget = canvas.size_point();
                canvas.change(|state| {
                    let kind = match form {
                        Some(form) => state.new_shape(form),
                        None => state.new_arrow(),
                    };
                    let middle = state.middle(widget);
                    state.add(kind, middle);
                });
                canvas.grab_focus();
            });
            actions.add_action(&action);
        }
        self.shapes.insert_action_group(ACTIONS, Some(&actions));
        self.shapes.set_menu_model(Some(&menu));
    }

    fn connect(&self) {
        let canvas = &self.canvas;
        let drawn = canvas.clone();
        self.pens.connect_active_notify(move |group| {
            let pen = Pen::ALL.get(group.active() as usize).copied();
            if let Some(pen) = pen
                && drawn.read(|state| state.pen != pen) == Some(true)
            {
                drawn.change(|state| {
                    state.deselect();
                    state.pen = pen;
                });
            }
        });
        let typed = canvas.clone();
        self.add_text.connect_clicked(move |_| typed.add_text(None));
        let (typed, families) = (canvas.clone(), self.families.clone());
        self.fonts.connect_selected_notify(move |fonts| {
            let family = families.get(fonts.selected() as usize);
            if let Some(family) = family
                && typed.read(|state| state.current_text().family != *family) == Some(true)
            {
                typed.change(|state| state.set_family(family));
            }
        });
        let typed = canvas.clone();
        self.align.connect_clicked(move |_| {
            typed.change(State::next_align);
        });
        let styled = canvas.clone();
        self.style.connect_clicked(move |_| {
            styled.change(State::next_style);
        });
        for (color, swatch) in &self.swatches {
            let (canvas, color) = (canvas.clone(), *color);
            swatch.connect_clicked(move |_| {
                canvas.change(|state| state.set_color(color));
            });
        }
        let colored = canvas.clone();
        self.custom.connect_rgba_notify(move |button| {
            let color = button.rgba();
            if colored.read(|state| state.color() != color) == Some(true) {
                colored.change(|state| state.set_color(color));
            }
        });
        let picked = canvas.clone();
        self.picker.connect_clicked(move |button| {
            picked.set_picking(button.is_active());
        });
        let sized = canvas.clone();
        self.size.connect_change_value(move |_, _, value| {
            sized.change(|state| state.set_level(value.clamp(0.0, 1.0)));
            glib::Propagation::Proceed
        });
        let cleared = canvas.clone();
        self.clear.connect_clicked(move |button| {
            let cleared = cleared.clone();
            confirm(
                button,
                &gettext("Clear All?"),
                &gettext("All drawings, texts and stickers will be removed."),
                &gettext("Clear All"),
                move || {
                    cleared.stop_typing();
                    cleared.change(State::clear);
                },
            );
        });
    }

    pub fn sync(&self, mode: Mode) {
        self.canvas.read(|state| {
            let kind = state.selected_mark().map(|mark| &mark.kind);
            let is_drawing = mode == Mode::Draw;
            let is_text = matches!(kind, Some(Kind::Text(_)));
            self.pens.set_visible(is_drawing);
            self.pens.set_active(state.pen as u32);
            self.shapes.set_visible(is_drawing);
            self.add_text.set_visible(mode == Mode::Text);
            self.add_sticker.set_visible(mode == Mode::Stickers);

            let has_text = is_text || mode == Mode::Text && kind.is_none();
            self.fonts.set_visible(has_text);
            self.align.set_visible(has_text);
            let text = state.current_text();
            let family = self.families.iter().position(|name| *name == text.family);
            self.fonts.set_selected(family.unwrap_or(0) as u32);
            self.align.set_icon_name(match text.align {
                Align::Left => "format-justify-left-symbolic",
                Align::Center => "format-justify-center-symbolic",
                Align::Right => "format-justify-right-symbolic",
            });
            let style = match kind {
                Some(Kind::Shape(_)) => Some("ggram-fill-symbolic"),
                Some(Kind::Arrow(_)) => Some("ggram-pen-arrow-symbolic"),
                _ if has_text => Some("ggram-text-box-symbolic"),
                _ => None,
            };
            self.style.set_visible(style.is_some());
            if let Some(icon) = style {
                self.style.set_icon_name(icon);
            }

            let has_color = match kind {
                Some(Kind::Sticker(_)) => false,
                Some(_) => true,
                None => mode == Mode::Text || is_drawing && state.pen.has_color(),
            };
            // Grey rather than gone, so the pens stay under the pointer.
            self.colors.set_visible(has_color || is_drawing);
            self.colors.set_sensitive(has_color);
            let color = state.color();
            for (own, swatch) in &self.swatches {
                swatch.set_active(*own == color);
            }
            self.custom.set_rgba(&color);
            self.picker.set_active(self.canvas.is_picking());
            self.size
                .set_visible(kind.is_some() || matches!(mode, Mode::Draw | Mode::Text));
            self.size.set_value(state.level());
            let has_any = !state.edit.strokes.is_empty() || !state.edit.marks.is_empty();
            self.clear.set_sensitive(has_any);
        });
    }
}

pub fn color(hex: u32) -> gdk::RGBA {
    let part = |shift: u32| (hex >> shift & 0xff) as f32 / 255.0;
    gdk::RGBA::new(part(16), part(8), part(0), 1.0)
}

fn colors() -> [(String, gdk::RGBA); 8] {
    [
        (gettext("Red"), 0xff_453a),
        (gettext("Orange"), 0xff_8a00),
        (gettext("Yellow"), 0xff_d60a),
        (gettext("Green"), 0x34_c759),
        (gettext("Mint"), 0x63_e6e2),
        (gettext("Blue"), 0x0a_84ff),
        (gettext("Purple"), 0xbf_5af2),
        (gettext("White"), 0xff_ffff),
    ]
    .map(|(name, hex)| (name, color(hex)))
}

fn describe(widget: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>), label: &str) {
    widget.set_tooltip_text(Some(label));
    widget.update_property(&[gtk::accessible::Property::Label(label)]);
}

fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .css_classes(["flat", "circular"])
        .build();
    describe(&button, label);
    button
}

fn swatch(name: &str, color: gdk::RGBA) -> gtk::ToggleButton {
    let dot = gtk::DrawingArea::builder()
        .content_width(SWATCH)
        .content_height(SWATCH)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    dot.set_draw_func(move |_, cr, width, height| {
        let (x, y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        cr.arc(x, y, x.min(y) - 0.5, 0.0, std::f64::consts::TAU);
        super::paint::set_color(cr, color);
        let _ = cr.fill_preserve();
        // White needs an edge on a light window.
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.2);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    });
    let button = gtk::ToggleButton::builder()
        .child(&dot)
        .css_classes(["flat", "circular", "color-swatch"])
        .build();
    describe(&button, name);
    button
}

fn pen_group() -> adw::ToggleGroup {
    let group = adw::ToggleGroup::builder().css_classes(["round"]).build();
    for pen in Pen::ALL {
        let (icon, name) = match pen {
            Pen::Line => ("ggram-pen-symbolic", gettext("Pen")),
            Pen::Arrow => ("ggram-pen-arrow-symbolic", gettext("Arrow")),
            Pen::Marker => ("ggram-marker-symbolic", gettext("Marker")),
            Pen::Neon => ("ggram-neon-symbolic", gettext("Neon")),
            Pen::Blur => ("ggram-blur-symbolic", gettext("Blur")),
            Pen::Eraser => ("ggram-eraser-symbolic", gettext("Eraser")),
        };
        group.add(adw::Toggle::builder().icon_name(icon).tooltip(name).build());
    }
    group
}

/// Every font's name is written in it.
fn font_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&gtk::Label::builder().xalign(0.0).build()));
        }
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>();
        let label = item
            .and_then(gtk::ListItem::child)
            .and_downcast::<gtk::Label>();
        let name = item
            .and_then(gtk::ListItem::item)
            .and_downcast::<gtk::StringObject>();
        if let (Some(label), Some(name)) = (label, name) {
            let name = name.string();
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrString::new_family(&name));
            label.set_attributes(Some(&attributes));
            label.set_label(&name);
        }
    });
    factory
}
