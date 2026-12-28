//! The picker as a panel beside the chat, where the window is wide enough for it.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::{Pick, Picker, SharedWays, create, send_with};
use crate::components::pane_resize::{MIN_CHAT_WIDTH, PaneResize};
use crate::features::media::animation::set_resting;
use crate::modules::preferences::{self, PICKER_WIDTH};

const MARGIN: i32 = 8;
const PAGE_FADE_MS: u32 = 150;

/// Its content is made when it is first shown.
#[derive(Clone)]
pub struct Dock {
    /// Has the handle that resizes the panel over it.
    pub root: gtk::Overlay,
    /// The picker, or what a search in the chat found.
    pages: gtk::Stack,
    view: adw::ToolbarView,
    results: adw::ToolbarView,
    chat_id: Rc<Cell<i64>>,
    picker: Rc<OnceCell<Rc<Picker>>>,
    /// Over the picker while it can't be used.
    note: gtk::Box,
}

impl Dock {
    pub fn new() -> Self {
        let view = adw::ToolbarView::new();
        let results = adw::ToolbarView::new();
        let title = adw::WindowTitle::new(&gettext("Results"), "");
        results.add_top_bar(&adw::HeaderBar::builder().title_widget(&title).build());
        let pages = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(PAGE_FADE_MS)
            .build();
        pages.add_child(&view);
        pages.add_child(&results);
        Self {
            root: gtk::Overlay::builder().child(&pages).build(),
            pages,
            view,
            results,
            chat_id: Rc::default(),
            picker: Rc::default(),
            note: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(12)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .css_classes(["card", "picker-note"])
                .visible(false)
                .build(),
        }
    }

    pub fn set_results(&self, results: &gtk::Widget) {
        self.results.set_content(Some(results));
    }

    /// Puts the results in the place of the picker.
    pub fn show_results(&self, is_shown: bool) {
        let page = if is_shown { &self.results } else { &self.view };
        if self.pages.visible_child().as_ref() != Some(page.upcast_ref()) {
            self.pages.set_visible_child(page);
        }
    }

    /// The chat the picks go to.
    pub fn set_chat(&self, chat_id: i64) {
        let is_new = self.chat_id.replace(chat_id) != chat_id;
        if let Some(picker) = self.picker.get()
            && is_new
            && picker.content.is_mapped()
            && !picker.is_waiting.get()
        {
            picker.refresh();
        }
    }

    pub fn build(
        &self,
        panel: &adw::OverlaySplitView,
        ways: SharedWays,
        on_pick: impl Fn(Pick) + 'static,
        on_hide: impl Fn() + 'static,
    ) {
        if self.picker.get().is_some() {
            return;
        }
        let on_pick: Rc<dyn Fn(Pick)> = Rc::new(on_pick);
        let send = send_with(on_pick.clone());
        let picker = create(self.chat_id.clone(), Some(ways), on_pick, send, || {}, true);
        let header = adw::HeaderBar::builder()
            .title_widget(&picker.search)
            .build();
        picker.search.set_hexpand(true);
        self.view.add_top_bar(&header);

        picker.content.append(&picker.stack);
        picker.content.append(&picker.bottom);
        picker.content.set_margin_start(MARGIN);
        picker.content.set_margin_end(MARGIN);
        picker.content.set_margin_bottom(MARGIN);
        // The panel's width decides.
        picker.content.set_width_request(-1);
        let fit = {
            let picker = Rc::downgrade(&picker);
            move |panel: &adw::OverlaySplitView| {
                if let Some(picker) = picker.upgrade() {
                    picker.set_width(panel.max_sidebar_width() as i32 - 2 * MARGIN);
                }
            }
        };
        fit(panel);
        panel.connect_max_sidebar_width_notify(fit);
        // It may stay open for hours: dozens of stickers move only under the pointer.
        set_resting(&picker.content, true);
        let pointer = gtk::EventControllerMotion::new();
        let (entered, left) = (picker.content.downgrade(), Rc::downgrade(&picker));
        pointer.connect_enter(move |_, _, _| {
            if let Some(content) = entered.upgrade() {
                set_resting(&content, false);
            }
        });
        pointer.connect_leave(move |_| {
            if let Some(picker) = left.upgrade() {
                set_resting(&picker.content, true);
                picker.refresh_stale();
            }
        });
        picker.content.add_controller(pointer);

        let overlay = gtk::Overlay::builder().child(&picker.content).build();
        overlay.add_overlay(&self.note);
        self.view.set_content(Some(&overlay));

        self.note
            .append(&gtk::Label::new(Some(&gettext("Nothing can be sent here"))));
        let hide = gtk::Button::builder()
            .label(gettext("Hide Panel"))
            .css_classes(["pill"])
            .halign(gtk::Align::Center)
            .build();
        hide.connect_clicked(move |_| on_hide());
        self.note.append(&hide);
        let _ = self.picker.set(picker);
    }

    /// Where nothing can be sent the panel stays, grayed out: the chat keeps its place.
    pub fn set_usable(&self, is_usable: bool) {
        self.note.set_visible(!is_usable);
        if let Some(picker) = self.picker.get() {
            picker.content.set_sensitive(is_usable);
            picker.search.set_sensitive(is_usable);
            if !is_usable {
                set_resting(&picker.content, true);
            }
        }
    }
}

/// Collapses the panel in a window without the room for it, the chat list and the chat.
pub struct PanelBreakpoint {
    breakpoint: adw::Breakpoint,
    sidebar_width: Cell<i32>,
    panel_width: Cell<i32>,
}

impl PanelBreakpoint {
    pub fn set_sidebar_width(&self, width: i32) {
        self.sidebar_width.set(width);
        self.update();
    }

    fn set_panel_width(&self, width: i32) {
        self.panel_width.set(width);
        self.update();
    }

    fn update(&self) {
        let width = self.sidebar_width.get() + MIN_CHAT_WIDTH + self.panel_width.get();
        self.breakpoint
            .set_condition(Some(&adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                f64::from(width),
                adw::LengthUnit::Sp,
            )));
    }
}

pub fn add_breakpoint(
    window: &adw::ApplicationWindow,
    panel: &adw::OverlaySplitView,
) -> Rc<PanelBreakpoint> {
    let condition = adw::BreakpointCondition::new_ratio(
        adw::BreakpointConditionRatioType::MaxAspectRatio,
        0,
        1,
    );
    let this = PanelBreakpoint {
        breakpoint: adw::Breakpoint::new(condition),
        sidebar_width: Cell::new(preferences::SIDEBAR_WIDTH),
        panel_width: Cell::new(PICKER_WIDTH),
    };
    this.update();
    collapse_in(&this.breakpoint, panel);
    window.add_breakpoint(this.breakpoint.clone());
    Rc::new(this)
}

pub fn install_resize(panel: &adw::OverlaySplitView, breakpoint: Rc<PanelBreakpoint>) {
    let Some(overlay) = panel.sidebar().and_downcast::<gtk::Overlay>() else {
        return;
    };
    let pane = PaneResize {
        split: panel.clone(),
        label: gettext("Panel width"),
        default: PICKER_WIDTH,
        on_width: Box::new(move |width| breakpoint.set_panel_width(width)),
        save: |width| {
            preferences::update(|preferences| preferences.picker_width = width);
        },
    };
    pane.install(&overlay, preferences::load().picker_width);
}

/// Only one breakpoint applies at a time: every narrower window breakpoint must collapse
/// the panel too, or its hidden width adds to the window's minimum width. A collapsed
/// split view still holds its content to the sidebar's minimum width, so that drops to 0.
pub fn collapse_in(breakpoint: &adw::Breakpoint, panel: &adw::OverlaySplitView) {
    breakpoint.add_setter(panel, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(panel, "min-sidebar-width", Some(&0.0_f64.to_value()));
}
