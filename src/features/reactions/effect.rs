//! What bursts around a reaction that the user has just given.

use std::time::Duration;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::enums::EmojiReaction;
use tdlib_rs::functions;

use super::{Pick, Symbol};
use crate::components::name_tag;
use crate::components::widgets::animations_enabled;
use crate::features::media::{self, animation};
use crate::libs::tdlib;
use crate::modules::power::{self, Motion};

const SIDE: i32 = 110;
/// The message is rebuilt with its new reaction once Telegram has answered.
const PILL_WAIT: Duration = Duration::from_millis(50);
const PILL_TRIES: usize = 20;
const POP_CLASS: &str = "popping";
const POP_LENGTH: Duration = Duration::from_millis(400);

pub(super) fn pill_name(message_id: i64, symbol: &Symbol) -> String {
    format!("reaction-{message_id}-{}", symbol.key())
}

/// Plays over `stage`, which the message is in. Without an effect the reaction only pops.
pub fn play(stage: &gtk::Overlay, pick: &Pick) {
    if pick.is_chosen || !animations_enabled() || !power::allows(Motion::ReactionEffects) {
        return;
    }
    let (stage, symbol) = (stage.clone(), pick.symbol.clone());
    let name = pill_name(pick.message_id, &symbol);
    glib::spawn_future_local(async move {
        let around = match &symbol {
            Symbol::Emoji(emoji) => {
                let request = functions::get_emoji_reaction(emoji.clone(), tdlib::client_id());
                let answer = tdlib::call(request).await;
                answer
                    .ok()
                    .and_then(|EmojiReaction::EmojiReaction(it)| it.around_animation)
            }
            Symbol::Custom(_) => None,
        };
        let Some(pill) = find_pill(&stage, &name).await else {
            return;
        };
        pop(&pill);
        let Some(around) = around else { return };
        let effect = media::sticker_media(&around, SIDE);
        let (Some(format), Some(bounds)) = (effect.motion, pill.compute_bounds(&stage)) else {
            return;
        };
        // The emoji is at the start of the pill.
        let middle = (
            bounds.x() + bounds.height() * 0.75,
            bounds.y() + bounds.height() / 2.0,
        );
        let picture = gtk::Picture::builder()
            .width_request(SIDE)
            .height_request(SIDE)
            .build();
        // Margins could not place it beyond the chat's edge, which many pills are close to.
        let place = gtk::Fixed::builder().can_target(false).build();
        let half = f64::from(SIDE) / 2.0;
        place.put(
            &picture,
            f64::from(middle.0) - half,
            f64::from(middle.1) - half,
        );
        stage.add_overlay(&place);
        animation::play_once(&picture, &effect.file, format, (SIDE, SIDE)).await;
        stage.remove_overlay(&place);
    });
}

async fn find_pill(stage: &gtk::Overlay, name: &str) -> Option<gtk::Widget> {
    for _ in 0..PILL_TRIES {
        if let Some(pill) = find(stage.upcast_ref(), name) {
            return Some(pill);
        }
        glib::timeout_future(PILL_WAIT).await;
    }
    None
}

fn find(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if !widget.is_mapped() {
        return None;
    }
    if name_tag::is(widget, name) && widget.has_css_class("chosen") {
        return Some(widget.clone());
    }
    std::iter::successors(widget.first_child(), |child| child.next_sibling())
        .find_map(|child| find(&child, name))
}

fn pop(pill: &gtk::Widget) {
    pill.add_css_class(POP_CLASS);
    let pill = pill.downgrade();
    glib::timeout_add_local_once(POP_LENGTH, move || {
        if let Some(pill) = pill.upgrade() {
            pill.remove_css_class(POP_CLASS);
        }
    });
}
