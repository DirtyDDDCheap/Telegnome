use std::cmp::Ordering;
use std::collections::HashSet;

use relm4::adw::prelude::*;
use relm4::typed_view::list::TypedListView;
use relm4::{ComponentSender, adw, gtk};
use tdlib_rs::enums::ChatList as TdChatList;
use tdlib_rs::functions;

use super::keys::Highlight;
use super::row::ChatRow;
use super::{ChatList, ChatListMsg, ChatListOutput, SWITCH_MS, drop, open_row_click, reorder};
use crate::features::sidebar::archive;
use crate::libs::tdlib::{call, client_id};
use crate::modules::communities;
use crate::modules::store::{self, SharedStore};

/// One of TDLib's lists with its rows. It keeps its place while another one is shown, and
/// catches up with what changed when it is shown again.
pub(super) struct ListPage {
    pub(super) list: TdChatList,
    pub(super) rows: TypedListView<ChatRow, gtk::SingleSelection>,
    pub(super) root: gtk::ScrolledWindow,
    pub(super) highlight: Highlight,
    /// Chats that changed while another list was shown.
    pub(super) stale: HashSet<i64>,
    pub(super) is_loading: bool,
    /// TDLib answered 404: every chat of the list is loaded.
    pub(super) has_all_chats: bool,
}

impl ListPage {
    pub(super) fn new(
        list: TdChatList,
        store: SharedStore,
        sender: &ComponentSender<ChatList>,
    ) -> Self {
        let rows = TypedListView::<ChatRow, gtk::SingleSelection>::with_sorting();
        rows.selection_model.set_autoselect(false);
        rows.selection_model.set_can_unselect(true);
        rows.selection_model
            .set_selected(gtk::INVALID_LIST_POSITION);
        let changes = sender.input_sender().clone();
        rows.selection_model
            .connect_selected_notify(move |_| changes.emit(ChatListMsg::SelectionChanged));
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("chat-list");
        let clicks = sender.input_sender().clone();
        rows.view.add_controller(open_row_click(move || {
            clicks.emit(ChatListMsg::ClickedOpen)
        }));
        let (open, dropped) = (
            sender.input_sender().clone(),
            sender.output_sender().clone(),
        );
        drop::install(
            &rows.view,
            move |chat_id| open.emit(ChatListMsg::Show(chat_id)),
            move |chat_id, paths| dropped.emit(ChatListOutput::Drop { chat_id, paths }),
        );
        let (failed, pinned_in) = (sender.input_sender().clone(), list.clone());
        let order_in = list.clone();
        reorder::install(
            &rows.view,
            move || store::pinned_chats(&store.borrow(), &order_in),
            move |order| {
                let request = functions::set_pinned_chats(pinned_in.clone(), order, client_id());
                let failed = failed.clone();
                relm4::spawn_local(async move {
                    if let Err(error) = call(request).await {
                        failed.emit(ChatListMsg::Failed(error.to_string()));
                    }
                });
            },
        );

        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&rows.view)
            .build();
        let edges = sender.input_sender().clone();
        root.connect_edge_reached(move |_, edge| {
            if edge == gtk::PositionType::Bottom {
                edges.emit(ChatListMsg::LoadMore);
            }
        });
        Self {
            list,
            rows,
            root,
            highlight: Highlight::default(),
            stale: HashSet::new(),
            is_loading: false,
            has_all_chats: false,
        }
    }

    pub(super) fn scroll_to_top(&self) {
        let adjustment = self.root.vadjustment();
        let target = adw::PropertyAnimationTarget::new(&adjustment, "value");
        adw::TimedAnimation::builder()
            .widget(&self.root)
            .value_from(adjustment.value())
            .value_to(0.0)
            .duration(SWITCH_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&target)
            .build()
            .play();
    }

    pub(super) fn select(&self, chat_id: Option<i64>) {
        let model = &self.rows.selection_model;
        let position = chat_id.and_then(|chat_id| {
            (0..model.n_items()).find(|&i| {
                self.rows
                    .get_visible(i)
                    .is_some_and(|item| item.borrow().id == chat_id)
            })
        });
        model.set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
    }
}

impl ChatList {
    /// Slides to a folder or the main list; the archive takes their place at once.
    pub(super) fn show_list(&mut self, list: TdChatList, sender: &ComponentSender<Self>) {
        let transition = self.transition_to(&list);
        self.add_page(&list, sender);
        *self.shown.borrow_mut() = list;
        self.refresh_stale();
        self.swipe_buttons.close_now();
        for page in &self.pages {
            page.highlight.clear(&page.rows);
        }
        let root = &self.shown_page().root;
        self.stack.set_transition_type(transition);
        self.stack.set_visible_child(root);
        self.strip.slide();

        let page = self.shown_page();
        let is_partial = !page.is_loading && !page.has_all_chats;
        if is_partial && !matches!(page.list, TdChatList::Main) {
            self.request_chats(&self.shown_list(), sender);
        }
    }

    /// Fills the folders' pages before they are shown, and drops those of deleted folders.
    pub(super) fn set_folders(&mut self, lists: Vec<TdChatList>, sender: &ComponentSender<Self>) {
        let shown = self.shown_list();
        self.pages.retain(|page| {
            let is_kept = !matches!(page.list, TdChatList::Folder(_))
                || page.list == shown
                || lists.contains(&page.list);
            if !is_kept {
                self.stack.remove(&page.root);
            }
            is_kept
        });
        for list in &lists {
            self.add_page(list, sender);
        }
        self.folders = lists;
    }

    /// The page starts with the chats known already. The app loads the main list itself.
    pub(super) fn add_page(&mut self, list: &TdChatList, sender: &ComponentSender<Self>) {
        if self.pages.iter().any(|page| page.list == *list) {
            return;
        }

        let mut page = ListPage::new(list.clone(), self.store.clone(), sender);
        let ids: Vec<i64> = {
            let store = self.store.borrow();
            let collapsed = store.communities.collapsed().map(communities::row_id);
            let rows = collapsed.chain([archive::ROW_ID]);
            store.chats.keys().copied().chain(rows).collect()
        };
        page.rows
            .extend_from_iter(ids.into_iter().filter_map(|id| self.build_row(id, list)));
        page.select(self.open_row_id(list));
        self.stack.add_child(&page.root);
        self.pages.push(page);
        if !matches!(list, TdChatList::Main) {
            self.request_chats(list, sender);
        }
    }

    fn transition_to(&self, list: &TdChatList) -> gtk::StackTransitionType {
        let place = |list: &TdChatList| self.folders.iter().position(|folder| folder == list);
        let (Some(from), Some(to)) = (place(&self.shown_list()), place(list)) else {
            return gtk::StackTransitionType::None;
        };
        match to.cmp(&from) {
            Ordering::Less => gtk::StackTransitionType::SlideRight,
            Ordering::Equal => gtk::StackTransitionType::None,
            Ordering::Greater => gtk::StackTransitionType::SlideLeft,
        }
    }
}
