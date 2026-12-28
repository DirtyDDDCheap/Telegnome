//! The small emoji beside the time of a message with an effect. A click plays it again.

use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk::prelude::*;
use relm4::gtk::{self, glib};

use super::{find, known};
use crate::libs::emoji::as_picture;

pub const EFFECT_CLASS: &str = "effect-mark";
pub const PLAY_ACTION: &str = "msg.play-effect";

#[derive(Clone)]
pub struct Mark {
    pub root: gtk::Label,
    /// The message and its effect.
    shown: Rc<Cell<(i64, i64)>>,
}

impl Mark {
    pub fn new() -> Self {
        let root = gtk::Label::builder().css_classes([EFFECT_CLASS]).build();
        root.set_cursor_from_name(Some("pointer"));
        let shown = Rc::new(Cell::new((0, 0)));
        let click = gtk::GestureClick::new();
        let message = shown.clone();
        click.connect_pressed(move |click, _, _, _| {
            click.set_state(gtk::EventSequenceState::Claimed);
            if let Some(mark) = click.widget() {
                let id = message.get().0.to_variant();
                let _ = mark.activate_action(PLAY_ACTION, Some(&id));
            }
        });
        root.add_controller(click);
        Self { root, shown }
    }

    pub fn show(&self, message_id: i64, effect_id: i64) {
        self.shown.set((message_id, effect_id));
        self.root.set_visible(effect_id != 0);
        if effect_id == 0 {
            return;
        }
        if let Some(effect) = known(effect_id) {
            self.root.set_label(&as_picture(&effect.emoji));
            return;
        }
        self.root.set_label("");
        let (root, shown) = (self.root.downgrade(), self.shown.clone());
        glib::spawn_future_local(async move {
            let effect = find(effect_id).await;
            if let (Some(effect), Some(root)) = (effect, root.upgrade())
                && shown.get().1 == effect_id
            {
                root.set_label(&as_picture(&effect.emoji));
            }
        });
    }
}
