//! What a sticker or a round video message replies to, or was forwarded from, stands beside it:
//! there is no bubble to hold it.

use crate::components::new_row::part;
use std::cell::OnceCell;

use relm4::gtk;
use relm4::gtk::prelude::*;

/// With the padding of `.aside`, 6 px.
const GAP: i32 = 3;

/// Rows are recycled and few of them need this, so the widgets move only for those: another box
/// around every bubble would cost each row a measure.
#[derive(Default)]
pub struct Aside {
    boxes: OnceCell<Boxes>,
    is_used: bool,
}

struct Boxes {
    /// Takes the place of the picture in the bubble.
    line: gtk::Box,
    /// The picture and its time.
    picture: gtk::Box,
    notes: gtk::Box,
    /// Cuts the notes off where a narrow window has no room, instead of widening the whole list.
    frame: gtk::ScrolledWindow,
}

/// The parts of a bubble in their usual order; `below` ends it with the time.
pub struct Parts<'a> {
    pub bubble: &'a gtk::Box,
    pub author: &'a gtk::Label,
    pub forward: &'a gtk::Label,
    pub reply: &'a gtk::Box,
    pub picture: &'a gtk::Overlay,
    pub above_time: &'a gtk::Box,
    pub time: &'a gtk::Grid,
}

impl Boxes {
    fn new() -> Self {
        let vertical = |spacing: i32| {
            part()
                .orientation(gtk::Orientation::Vertical)
                .spacing(spacing)
                .build()
        };
        let notes = vertical(4);
        notes.set_valign(gtk::Align::Start);
        notes.add_css_class("aside");
        let frame = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .valign(gtk::Align::Start)
            .child(&notes)
            .build();
        // The wheel belongs to the chat.
        let controllers = frame.observe_controllers();
        for index in 0..controllers.n_items() {
            if let Some(controller) = controllers
                .item(index)
                .and_downcast::<gtk::EventController>()
            {
                controller.set_propagation_phase(gtk::PropagationPhase::None);
            }
        }
        Self {
            line: gtk::Box::new(gtk::Orientation::Horizontal, GAP),
            picture: vertical(4),
            notes,
            frame,
        }
    }
}

impl Aside {
    pub fn place(&mut self, parts: &Parts, is_aside: bool, is_outgoing: bool) {
        if !is_aside && !self.is_used {
            return;
        }
        let was_used = std::mem::replace(&mut self.is_used, is_aside);
        let boxes = self.boxes.get_or_init(Boxes::new);
        if was_used != is_aside {
            if is_aside {
                boxes.move_out(parts);
            } else {
                boxes.move_back(parts);
            }
        }
        if is_aside {
            let align = if is_outgoing {
                gtk::Align::End
            } else {
                gtk::Align::Start
            };
            parts.forward.set_halign(align);
            parts.reply.set_halign(align);
            // Towards the middle of the chat.
            let before = (!is_outgoing).then_some(&boxes.picture);
            boxes.line.reorder_child_after(&boxes.frame, before);
        }
    }

    /// A narrow window would squeeze the circle. Called once the picture is set.
    pub fn keep_picture_size(&self) {
        if let Some(boxes) = self.boxes.get().filter(|_| self.is_used) {
            let Some(picture) = boxes.picture.first_child() else {
                return;
            };
            picture.set_size_request(-1, -1);
            let (_, width, ..) = picture.measure(gtk::Orientation::Horizontal, -1);
            let (_, height, ..) = picture.measure(gtk::Orientation::Vertical, width);
            picture.set_size_request(width, height);
        }
    }
}

impl Boxes {
    fn move_out(&self, parts: &Parts) {
        let bubble = parts.bubble;
        for (widget, to) in [
            (parts.forward.upcast_ref::<gtk::Widget>(), &self.notes),
            (parts.reply.upcast_ref(), &self.notes),
            (parts.picture.upcast_ref(), &self.picture),
            (parts.time.upcast_ref(), &self.picture),
        ] {
            bubble.remove(widget);
            to.append(widget);
        }
        self.line.append(&self.picture);
        self.line.append(&self.frame);
        bubble.insert_child_after(&self.line, Some(parts.author));
    }

    fn move_back(&self, parts: &Parts) {
        let bubble = parts.bubble;
        parts.forward.set_halign(gtk::Align::Fill);
        parts.reply.set_halign(gtk::Align::Fill);
        self.notes.remove(parts.forward);
        self.notes.remove(parts.reply);
        self.picture.remove(parts.picture);
        parts.picture.set_size_request(-1, -1);
        self.picture.remove(parts.time);
        self.line.remove(&self.picture);
        self.line.remove(&self.frame);
        bubble.remove(&self.line);
        bubble.insert_child_after(parts.forward, Some(parts.author));
        bubble.insert_child_after(parts.reply, Some(parts.forward));
        bubble.insert_child_after(parts.picture, Some(parts.reply));
        bubble.insert_child_after(parts.time, Some(parts.above_time));
    }
}
