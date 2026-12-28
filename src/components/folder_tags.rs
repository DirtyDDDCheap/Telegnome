//! The folders of a chat as colored tags in one line. What doesn't fit is counted at its end.

use std::cell::{Cell, RefCell};

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{glib, graphene, gsk, pango};

use crate::components::classes::Classes;
use crate::components::name_colors;
use crate::modules::folder_tags::FolderTag;

const GAP: i32 = 4;
const COUNT_PADDING: i32 = 4;
const COUNT_ALPHA: f32 = 0.12;
const RADIUS: f32 = 4.0;

/// How many tags are shown when a count stands for the others.
fn fitting(widths: &[i32], available: i32, count_width: i32) -> usize {
    let ends = widths.iter().scan(-GAP, |end, width| {
        *end += GAP + width;
        Some(*end)
    });
    let ends: Vec<i32> = ends.collect();
    if ends.last().is_none_or(|end| *end <= available) {
        return widths.len();
    }
    let room = available - GAP - count_width;
    ends.iter().take_while(|end| **end <= room).count()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FolderTags {
        pub labels: RefCell<Vec<gtk::Label>>,
        pub shown: Cell<usize>,
        /// Where the count of the hidden ones is, and how many there are.
        pub count: Cell<Option<(i32, usize)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FolderTags {
        const NAME: &'static str = "GgramFolderTags";
        type Type = super::FolderTags;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("folder-tags");
        }
    }

    impl ObjectImpl for FolderTags {
        fn dispose(&self) {
            for label in self.labels.take() {
                label.unparent();
            }
        }
    }

    impl FolderTags {
        fn natural_widths(&self) -> Vec<i32> {
            let labels = self.labels.borrow();
            let labels = labels.iter().take(self.shown.get());
            labels
                .map(|label| label.measure(gtk::Orientation::Horizontal, -1).1)
                .collect()
        }

        fn count_layout(&self, hidden: usize) -> pango::Layout {
            let text = format!("+{hidden}");
            self.obj().create_pango_layout(Some(&text))
        }

        fn count_width(&self, hidden: usize) -> i32 {
            self.count_layout(hidden).pixel_size().0 + 2 * COUNT_PADDING
        }
    }

    impl WidgetImpl for FolderTags {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                let widths = self.natural_widths();
                let gaps = GAP * (widths.len().saturating_sub(1)) as i32;
                return (0, widths.iter().sum::<i32>() + gaps, -1, -1);
            }
            let labels = self.labels.borrow();
            let heights = labels.iter().map(|label| label.measure(orientation, -1).1);
            let height = heights.max().unwrap_or_default();
            let _ = for_size;
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let widths = self.natural_widths();
            let count_width = self.count_width(widths.len());
            let fitting = fitting(&widths, width, count_width);
            // One that is alone is cut off instead.
            let fitting = if widths.len() == 1 { 1 } else { fitting };
            let mut x = 0;
            for (index, label) in self.labels.borrow().iter().enumerate() {
                label.set_child_visible(index < fitting);
                if index >= fitting {
                    continue;
                }
                let own = widths[index].min(width);
                let place = gsk::Transform::new().translate(&graphene::Point::new(x as f32, 0.0));
                label.allocate(own, height, -1, Some(place));
                x += own + GAP;
            }
            let hidden = widths.len() - fitting;
            self.count.set((hidden > 0).then_some((x, hidden)));
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            let Some((x, hidden)) = self.count.get() else {
                return;
            };
            let layout = self.count_layout(hidden);
            let (text_width, text_height) = layout.pixel_size();
            let height = self.obj().height();
            let color = self.obj().color();
            let mut fill = color;
            fill.set_alpha(color.alpha() * COUNT_ALPHA);
            let area = graphene::Rect::new(
                x as f32,
                0.0,
                (text_width + 2 * COUNT_PADDING) as f32,
                height as f32,
            );
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(area, RADIUS));
            snapshot.append_color(&fill, &area);
            snapshot.pop();
            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                (x + COUNT_PADDING) as f32,
                ((height - text_height) / 2) as f32,
            ));
            snapshot.append_layout(&layout, &color);
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    pub struct FolderTags(ObjectSubclass<imp::FolderTags>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FolderTags {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FolderTags {
    pub fn set(&self, tags: &[FolderTag]) {
        let imp = self.imp();
        let mut labels = imp.labels.borrow_mut();
        while labels.len() < tags.len() {
            let label = gtk::Label::builder()
                .ellipsize(pango::EllipsizeMode::End)
                .single_line_mode(true)
                .build();
            label.set_parent(self);
            labels.push(label);
        }
        for (index, label) in labels.iter().enumerate() {
            label.set_visible(index < tags.len());
            let Some(tag) = tags.get(index) else {
                continue;
            };
            label.set_label(&tag.name);
            let [named, color] = name_colors::classes(tag.color);
            label.put_css_classes(&["folder-tag", &named, &color]);
        }
        drop(labels);
        imp.shown.set(tags.len());
        self.queue_resize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_takes_its_room_only_when_something_is_hidden() {
        let widths = [30, 40, 20];
        assert_eq!(fitting(&widths, 98, 20), 3);
        assert_eq!(fitting(&widths, 97, 20), 1);
        assert_eq!(fitting(&widths, 40, 20), 0);
        assert_eq!(fitting(&[], 0, 20), 0);
    }
}
