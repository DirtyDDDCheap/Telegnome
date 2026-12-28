//! Animations that a message in a private chat carries: one is picked in the menu of the send
//! button and plays over the chat when the message is first seen.

pub mod chooser;
mod mark;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{glib, graphene};
use tdlib_rs::enums::{MessageEffect as Answer, MessageEffectType, StickerFullType};
use tdlib_rs::functions;
use tdlib_rs::types::{File, MessageEffect, MessageSendOptions};

pub use mark::{EFFECT_CLASS, Mark};

use crate::components::widgets::animations_enabled;
use crate::features::media::{self, animation};
use crate::libs::animation::Format;
use crate::libs::tdlib;
use crate::modules::power::{self, Motion};

const SIDE: i32 = 200;
/// How far it reaches over the outer edge of the bubble, as in Telegram for macOS.
const OVERHANG: f32 = 18.0;
const LIFT: f32 = 10.0;

pub type SharedEffect = Rc<MessageEffect>;

thread_local! {
    static KNOWN: RefCell<HashMap<i64, SharedEffect>> = RefCell::default();
}

fn known(id: i64) -> Option<SharedEffect> {
    KNOWN.with_borrow(|known| known.get(&id).cloned())
}

pub async fn find(id: i64) -> Option<SharedEffect> {
    if let Some(effect) = known(id) {
        return Some(effect);
    }
    let request = functions::get_message_effect(id, tdlib::client_id());
    let Answer::MessageEffect(effect) = tdlib::call(request).await.ok()?;
    let effect = Rc::new(effect);
    KNOWN.with_borrow_mut(|known| known.insert(id, effect.clone()));
    Some(effect)
}

pub fn add_to(options: Option<MessageSendOptions>, effect_id: i64) -> Option<MessageSendOptions> {
    if effect_id == 0 {
        return options;
    }
    Some(MessageSendOptions {
        effect_id,
        ..options.unwrap_or_default()
    })
}

fn animation_of(effect: &MessageEffect) -> Option<(File, Format)> {
    match &effect.r#type {
        MessageEffectType::EmojiReaction(it) => {
            let shown = media::sticker_media(&it.effect_animation, SIDE);
            Some((shown.file, shown.motion?))
        }
        MessageEffectType::PremiumSticker(it) => match &it.sticker.full_type {
            StickerFullType::Regular(it) => Some((it.premium_animation.clone()?, Format::Lottie)),
            _ => None,
        },
    }
}

/// Plays beside `bubble`, a place on `stage`: at its right side, or mirrored at its left one.
pub fn play(stage: &gtk::Overlay, bubble: graphene::Rect, is_mirrored: bool, effect_id: i64) {
    if !animations_enabled() || !power::allows(Motion::ReactionEffects) {
        return;
    }
    let stage = stage.clone();
    glib::spawn_future_local(async move {
        let Some(effect) = find(effect_id).await else {
            return;
        };
        let Some((file, format)) = animation_of(&effect) else {
            return;
        };
        let side = SIDE as f32;
        let left = if is_mirrored {
            bubble.x() - OVERHANG
        } else {
            bubble.x() + bubble.width() + OVERHANG - side
        };
        let top = bubble.y() + (bubble.height() - side) / 2.0 - LIFT;
        // An overlay grows with what reaches over its edge.
        let within = |place: f32, room: i32| (place as i32).clamp(0, (room - SIDE).max(0));
        let picture = gtk::Picture::builder()
            .width_request(SIDE)
            .height_request(SIDE)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(within(left, stage.width()))
            .margin_top(within(top, stage.height()))
            .can_target(false)
            .build();
        if is_mirrored {
            picture.add_css_class("mirrored");
        }
        stage.add_overlay(&picture);
        animation::play_once(&picture, &file, format, (SIDE, SIDE)).await;
        stage.remove_overlay(&picture);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_keeps_the_other_options() {
        let silent = Some(MessageSendOptions {
            disable_notification: true,
            ..Default::default()
        });
        assert_eq!(add_to(None, 0), None);
        assert_eq!(add_to(silent.clone(), 0), silent);
        let options = add_to(silent, 7).expect("options");
        assert!(options.disable_notification && options.effect_id == 7);
    }
}
