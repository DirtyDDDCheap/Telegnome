use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};
use tdlib_rs::types::CommunityFullInfo;

use crate::components::widgets::KEEP_OPEN_CLASS;
use crate::modules::communities::Powers;
use crate::modules::store::SharedStore;

/// The dialog that the pages about a community are in. The pages hold it, so it holds them
/// weakly.
#[derive(Clone)]
pub struct Frame {
    pub store: SharedStore,
    /// 0 until the community exists.
    pub community_id: i64,
    navigation: glib::WeakRef<adw::NavigationView>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
}

impl Frame {
    pub fn new(
        store: &SharedStore,
        community_id: i64,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
    ) -> Self {
        Self {
            store: store.clone(),
            community_id,
            navigation: navigation.downgrade(),
            toasts: toasts.downgrade(),
        }
    }

    /// A dialog of its own; its first page has to be pushed.
    pub fn in_dialog(
        store: &SharedStore,
        community_id: i64,
        title: &str,
        keeps_open: bool,
    ) -> (Self, adw::Dialog) {
        let navigation = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&navigation));
        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(420)
            .content_height(600)
            .child(&toasts)
            .build();
        if keeps_open {
            dialog.add_css_class(KEEP_OPEN_CLASS);
        }
        (Self::new(store, community_id, &navigation, &toasts), dialog)
    }

    /// `None` once the dialog is closed.
    pub fn navigation(&self) -> Option<adw::NavigationView> {
        self.navigation.upgrade()
    }

    pub fn push(&self, title: &str, content: &impl IsA<gtk::Widget>, end: Option<&gtk::Button>) {
        let header = adw::HeaderBar::new();
        if let Some(end) = end {
            header.pack_end(end);
        }
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(content));
        if let Some(navigation) = self.navigation() {
            navigation.push(&adw::NavigationPage::new(&view, title));
        }
    }

    pub fn close(&self) {
        let dialog = self
            .navigation()
            .and_then(|navigation| navigation.ancestor(adw::Dialog::static_type()))
            .and_downcast::<adw::Dialog>();
        if let Some(dialog) = dialog {
            dialog.force_close();
        }
    }

    pub fn toast(&self, text: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            let toast = adw::Toast::builder().title(text).use_markup(false).build();
            toasts.add_toast(toast);
        }
    }

    pub fn powers(&self) -> Powers {
        let store = self.store.borrow();
        let community = store.communities.get(self.community_id);
        community.map(Powers::over).unwrap_or_default()
    }

    pub fn info(&self) -> Option<CommunityFullInfo> {
        self.info_of(self.community_id)
    }

    pub fn info_of(&self, community_id: i64) -> Option<CommunityFullInfo> {
        self.store.borrow().communities.full(community_id).cloned()
    }

    /// Leaves all pages but the first.
    pub fn back_to_start(&self) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let first = navigation.navigation_stack().item(0);
        if let Some(first) = first.and_downcast::<adw::NavigationPage>() {
            navigation.pop_to_page(&first);
        }
    }
}
