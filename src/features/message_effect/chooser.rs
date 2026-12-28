//! The effects above the menu of a send button.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use tdlib_rs::types::UpdateAvailableMessageEffects;

use super::{SharedEffect, find};
use crate::components::widgets::MenuParts;
use crate::features::picker::effect_chooser;
use crate::libs::emoji::as_picture;

const ROW: usize = 6;

/// What the send button of one message box or window offers, and what is picked there.
#[derive(Clone)]
pub struct Offer(Rc<Inner>);

type OnChange = dyn Fn(Option<&SharedEffect>);

struct Inner {
    /// Unset where Telegram takes no effects: outside private chats.
    ids: RefCell<Option<UpdateAvailableMessageEffects>>,
    is_premium: Cell<bool>,
    picked: RefCell<Option<SharedEffect>>,
    on_change: Box<OnChange>,
}

/// The effects that the user can send.
#[derive(Clone, Default)]
pub struct Effects {
    pub reactions: Vec<SharedEffect>,
    pub stickers: Vec<SharedEffect>,
}

impl Offer {
    pub fn new(on_change: impl Fn(Option<&SharedEffect>) + 'static) -> Self {
        Self(Rc::new(Inner {
            ids: RefCell::default(),
            is_premium: Cell::default(),
            picked: RefCell::default(),
            on_change: Box::new(on_change),
        }))
    }

    /// The same effects for another send button, with none picked.
    pub fn another(&self, on_change: impl Fn(Option<&SharedEffect>) + 'static) -> Self {
        let other = Self::new(on_change);
        other.set(self.0.ids.borrow().clone(), self.0.is_premium.get());
        other
    }

    pub fn set(&self, ids: Option<UpdateAvailableMessageEffects>, is_premium: bool) {
        self.0.is_premium.set(is_premium);
        *self.0.ids.borrow_mut() = ids;
    }

    pub fn is_empty(&self) -> bool {
        let ids = self.0.ids.borrow();
        ids.as_ref().is_none_or(|ids| {
            ids.reaction_effect_ids.is_empty() && ids.sticker_effect_ids.is_empty()
        })
    }

    pub fn picked(&self) -> Option<SharedEffect> {
        self.0.picked.borrow().clone()
    }

    /// 0 while none is picked.
    pub fn take(&self) -> i64 {
        self.0.picked.take().map_or(0, |effect| effect.id)
    }

    /// Picking the same one again takes it away.
    pub fn pick(&self, effect: Option<SharedEffect>) {
        let is_same =
            matches!((&effect, self.picked()), (Some(new), Some(old)) if new.id == old.id);
        let picked = effect.filter(|_| !is_same);
        self.0.picked.replace(picked.clone());
        (self.0.on_change)(picked.as_ref());
    }

    async fn load(&self, count: usize) -> Effects {
        let Some(ids) = self.0.ids.borrow().clone() else {
            return Effects::default();
        };
        let is_premium = self.0.is_premium.get();
        Effects {
            reactions: load(&ids.reaction_effect_ids, count, is_premium).await,
            stickers: load(&ids.sticker_effect_ids, count, is_premium).await,
        }
    }
}

async fn load(ids: &[i64], count: usize, is_premium: bool) -> Vec<SharedEffect> {
    let mut effects = Vec::new();
    for &id in ids {
        if effects.len() == count {
            break;
        }
        let effect = find(id).await;
        effects.extend(effect.filter(|effect| is_premium || !effect.is_premium));
    }
    effects
}

/// Puts the likeliest effects in the card above the menu's items.
pub fn fill(menu: &MenuParts, offer: &Offer) {
    if offer.is_empty() {
        return;
    }
    let (slot, popover, offer) = (menu.slot.clone(), menu.popover.downgrade(), offer.clone());
    glib::spawn_future_local(async move {
        let first = offer.load(ROW).await;
        if first.reactions.is_empty() {
            return;
        }
        slot.set_orientation(gtk::Orientation::Vertical);
        slot.add_css_class("menu-effects");
        let hint = gtk::Label::builder()
            .label(gettext("Add an animation effect"))
            .css_classes(["caption", "dim-label"])
            .build();
        slot.append(&hint);

        let row = gtk::Box::builder().halign(gtk::Align::Center).build();
        let picked = offer.picked().map(|effect| effect.id);
        for effect in first.reactions {
            let button = gtk::Button::builder()
                .label(as_picture(&effect.emoji))
                .css_classes(["flat", "reaction-quick"])
                .build();
            if picked == Some(effect.id) {
                button.add_css_class("picked");
            }
            let (offer, popover) = (offer.clone(), popover.clone());
            button.connect_clicked(move |_| {
                offer.pick(Some(effect.clone()));
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            });
            row.append(&button);
        }
        row.append(&more_button(&popover, &offer));
        slot.append(&row);
        slot.set_visible(true);
    });
}

fn more_button(menu: &glib::WeakRef<gtk::Popover>, offer: &Offer) -> gtk::MenuButton {
    let (menu, all, picked) = (menu.clone(), offer.clone(), offer.clone());
    let chooser =
        effect_chooser::popover(async move { all.load(usize::MAX).await }, move |effect| {
            picked.pick(Some(effect));
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
        });
    let label = gettext("More Effects");
    let button = gtk::MenuButton::builder()
        .icon_name("ggram-down-symbolic")
        .css_classes(["flat", "reaction-more"])
        .tooltip_text(&label)
        .valign(gtk::Align::Center)
        .popover(&chooser)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button
}
