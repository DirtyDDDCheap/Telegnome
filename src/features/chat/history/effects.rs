//! When the effects of messages play: once their message is first on the screen, and again with
//! a click on its mark.

use relm4::gtk::graphene;
use tdlib_rs::types::Message;

use super::jump::{row_widget, visible_rows};
use super::*;
use crate::features::message_effect;

/// The distance from the corner above the send button.
const PREVIEW_INSET: f32 = 100.0;

impl MessageHistory {
    pub(super) fn note_effect(&mut self, message: &Message) {
        if message.effect_id != 0 && !self.is_schedule {
            self.due_effects.insert(message.id);
        }
    }

    pub(super) fn play_due_effects(&mut self, stage: &gtk::Overlay) {
        if self.due_effects.is_empty()
            || self.awaits_target()
            || self.transition.is_held()
            || !self.is_watched()
        {
            return;
        }
        for (id, _) in visible_rows(&self.messages.view) {
            if self.due_effects.remove(&id) {
                self.play_effect(id, stage);
            }
        }
    }

    /// The bubble of a message that is in view.
    pub(super) fn bubble(&self, message_id: i64) -> Option<gtk::Widget> {
        let widget = row_widget(&self.messages.view, message_id)?;
        Some(bubble_in(&widget).unwrap_or(widget))
    }

    pub(super) fn play_effect(&self, message_id: i64, stage: &gtk::Overlay) {
        let Some((_, row)) = self.find_row(message_id) else {
            return;
        };
        let Some(bubble) = self.bubble(message_id) else {
            return;
        };
        if let Some(place) = bubble.compute_bounds(stage) {
            let is_mirrored = !row.is_outgoing && !bubble.has_css_class("listed");
            message_effect::play(stage, place, is_mirrored, row.effect_id);
        }
    }
}

pub(super) fn preview_effect(effect_id: i64, stage: &gtk::Overlay) {
    let (right, bottom) = (stage.width() as f32, stage.height() as f32);
    let corner = graphene::Rect::new(right, bottom - PREVIEW_INSET, 0.0, 0.0);
    message_effect::play(stage, corner, false, effect_id);
}

fn bubble_in(widget: &gtk::Widget) -> Option<gtk::Widget> {
    if widget.has_css_class("bubble") {
        return Some(widget.clone());
    }
    std::iter::successors(widget.first_child(), |child| child.next_sibling())
        .find_map(|child| bubble_in(&child))
}
