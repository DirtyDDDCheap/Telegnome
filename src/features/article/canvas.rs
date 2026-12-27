//! The text view of the article, with the shapes behind code and beside quotes.

use std::cell::RefCell;

use relm4::adw;
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{gdk, glib, graphene, gsk};

const RADIUS: f32 = 8.0;
const RULE_WIDTH: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Card,
    /// A line in the accent color.
    Rule,
}

/// Lines that share a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub shape: Shape,
    pub first: i32,
    pub last: i32,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub runs: RefCell<Vec<Run>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "GgramArticleCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::TextView;
    }

    impl ObjectImpl for Canvas {}
    impl WidgetImpl for Canvas {}

    impl TextViewImpl for Canvas {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            if layer != gtk::TextViewLayer::BelowText {
                return;
            }
            let view = self.obj();
            let buffer = view.buffer();
            let left = view.left_margin() as f32;
            let width = (view.width() - view.left_margin() - view.right_margin()) as f32;
            for run in self.runs.borrow().iter() {
                let (Some(first), Some(last)) = (
                    buffer.iter_at_line(run.first),
                    buffer.iter_at_line(run.last),
                ) else {
                    continue;
                };
                let top = view.line_yrange(&first).0;
                let (last_top, last_height) = view.line_yrange(&last);
                let (y, height) = (top as f32, (last_top + last_height - top) as f32);
                let (color, bounds, radius) = match run.shape {
                    Shape::Card => {
                        let shade = view.color().with_alpha(0.07);
                        (shade, graphene::Rect::new(left, y, width, height), RADIUS)
                    }
                    Shape::Rule => {
                        let bounds = graphene::Rect::new(left, y, RULE_WIDTH, height);
                        (accent(), bounds, RULE_WIDTH / 2.0)
                    }
                };
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, radius));
                snapshot.append_color(&color, &bounds);
                snapshot.pop();
            }
        }
    }

    fn accent() -> gdk::RGBA {
        adw::StyleManager::default().accent_color_rgba()
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget,
            gtk::Scrollable;
}

impl Canvas {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_runs(&self, runs: Vec<Run>) {
        if *self.imp().runs.borrow() != runs {
            self.imp().runs.replace(runs);
            self.queue_draw();
        }
    }
}
