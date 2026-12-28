//! The messages that were found. They stay in the panel beside the chat, where the window has
//! room for one; elsewhere they are a card over the chat, which goes once one is picked.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::typed_view::list::TypedListView;

use super::row::SearchResultRow;

/// Of the card. Seven and a half rows: the last one shows that there are more.
const MAX_HEIGHT: i32 = 300;

pub struct Found {
    /// Over the chat, as high as its rows need.
    pub card: gtk::Box,
    /// For the panel beside the chat.
    pub panel: gtk::Box,
    /// In one of the two.
    content: gtk::Box,
    /// In the panel, where the rows have two lines.
    is_docked: Rc<Cell<bool>>,
    pub rows: TypedListView<SearchResultRow, gtk::SingleSelection>,
    scroller: gtk::ScrolledWindow,
    nothing: gtk::Label,
}

impl Found {
    pub fn new(on_pick: impl Fn(u32) + 'static, on_end: impl Fn() + 'static) -> Self {
        let rows = TypedListView::<SearchResultRow, gtk::SingleSelection>::new();
        rows.selection_model.set_autoselect(false);
        rows.selection_model.set_can_unselect(true);
        // Not the selection: a row that only gets the focus is selected too.
        rows.view
            .connect_activate(move |_, position| on_pick(position));
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("search-results");
        rows.view.set_single_click_activate(true);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_HEIGHT)
            .child(&rows.view)
            .build();
        scroller.connect_edge_reached(move |_, edge| {
            if edge == gtk::PositionType::Bottom {
                on_end();
            }
        });
        let nothing = gtk::Label::builder()
            .label(gettext("No Results Found"))
            .css_classes(["dim-label", "search-nothing"])
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&scroller);
        content.append(&nothing);
        let card = gtk::Box::builder()
            .valign(gtk::Align::Start)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["search-found"])
            .visible(false)
            .build();
        card.append(&content);
        content.set_hexpand(true);
        Self {
            card,
            panel: gtk::Box::builder().css_classes(["search-panel"]).build(),
            content,
            is_docked: Rc::default(),
            rows,
            scroller,
            nothing,
        }
    }

    pub fn is_docked(&self) -> bool {
        self.is_docked.get()
    }

    /// The rows ask it which look they need.
    pub fn docking(&self) -> Rc<Cell<bool>> {
        self.is_docked.clone()
    }

    /// Moves the results from the card to the panel or back.
    pub fn dock(&self, is_docked: bool) {
        if self.is_docked.replace(is_docked) == is_docked {
            return;
        }
        let (from, to) = if is_docked {
            (&self.card, &self.panel)
        } else {
            (&self.panel, &self.card)
        };
        from.remove(&self.content);
        to.append(&self.content);
        self.scroller.set_vexpand(is_docked);
        self.scroller.set_propagate_natural_height(!is_docked);
        self.scroller
            .set_max_content_height(if is_docked { -1 } else { MAX_HEIGHT });
        // All rows get their other look.
        let factory = self.rows.view.factory();
        self.rows.view.set_factory(None::<&gtk::ListItemFactory>);
        self.rows.view.set_factory(factory.as_ref());
    }

    /// `is_open` counts for the card only: the panel shows whatever was found.
    pub fn show(&self, has_answer: bool, is_open: bool) {
        let is_empty = self.rows.is_empty();
        self.scroller.set_visible(!is_empty);
        self.nothing.set_visible(is_empty && has_answer);
        self.card
            .set_visible(!self.is_docked() && has_answer && is_open);
    }

    /// Marks the message that the chat shows.
    pub fn mark(&self, position: Option<u32>) {
        let place = position.unwrap_or(gtk::INVALID_LIST_POSITION);
        self.rows.selection_model.set_selected(place);
        if let Some(position) = position {
            self.rows
                .view
                .scroll_to(position, gtk::ListScrollFlags::NONE, None);
        }
    }
}
