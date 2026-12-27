use std::rc::Rc;

use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use tdlib_rs::enums::ChatMemberStatus;

use super::load::{know_person, sender_of};
use super::{Group, own_place};
use crate::modules::store::SharedStore;

/// Where the pages about a group are shown. Its pages hold it, so it holds them weakly.
#[derive(Clone)]
pub struct Frame {
    pub store: SharedStore,
    pub group: Group,
    navigation: glib::WeakRef<adw::NavigationView>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
    on_person: Rc<dyn Fn(i64)>,
}

impl Frame {
    /// `on_person` leaves the dialog for someone's profile.
    pub fn new(
        store: &SharedStore,
        group: Group,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        on_person: impl Fn(i64) + 'static,
    ) -> Self {
        Self {
            store: store.clone(),
            group,
            navigation: navigation.downgrade(),
            toasts: toasts.downgrade(),
            on_person: Rc::new(on_person),
        }
    }

    /// `None` once the dialog is closed.
    pub fn navigation(&self) -> Option<adw::NavigationView> {
        self.navigation.upgrade()
    }

    pub fn push(&self, page: &adw::NavigationPage) {
        if let Some(navigation) = self.navigation() {
            navigation.push(page);
        }
    }

    pub fn toast(&self, text: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            let toast = adw::Toast::builder().title(text).use_markup(false).build();
            toasts.add_toast(toast);
        }
    }

    pub fn open_person(&self, id: i64) {
        (self.on_person)(id);
    }

    pub fn name_of(&self, id: i64) -> String {
        self.store.borrow().sender_name(&sender_of(id))
    }

    /// Asks Telegram for a user that the store hasn't met yet.
    pub async fn know(&self, user_id: i64) {
        know_person(&self.store, user_id).await;
    }

    pub fn is_owner(&self) -> bool {
        own_place(&self.store.borrow(), self.group)
            .is_some_and(|(own, _)| matches!(own, ChatMemberStatus::Creator(_)))
    }
}
