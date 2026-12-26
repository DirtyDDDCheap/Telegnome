//! The picker as a panel beside the chat, where the window is wide enough for it.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use super::{Pick, Picker, WIDTH, create};
use crate::features::media::animation::set_resting;
use crate::modules::preferences;

const MARGIN: i32 = 8;
/// Fixed, so the chat's width only changes with the window.
pub const PANEL_WIDTH: f64 = (WIDTH + 2 * MARGIN) as f64;
/// With less room than this beside the chat list the picker is a popover: the chat would be
/// narrower than its minimum otherwise.
const COLLAPSE_CONTENT_WIDTH: i32 = 360 + PANEL_WIDTH as i32;

/// Its content is made when it is first shown.
#[derive(Clone)]
pub struct Dock {
    pub root: adw::ToolbarView,
    chat_id: Rc<Cell<i64>>,
    picker: Rc<OnceCell<Rc<Picker>>>,
    /// Over the picker while it can't be used.
    note: gtk::Box,
}

impl Dock {
    pub fn new() -> Self {
        Self {
            root: adw::ToolbarView::new(),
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

    /// The chat the picks go to.
    pub fn set_chat(&self, chat_id: i64) {
        let is_new = self.chat_id.replace(chat_id) != chat_id;
        if let Some(picker) = self.picker.get()
            && is_new
            && picker.content.is_mapped()
        {
            picker.refresh();
        }
    }

    pub fn build(&self, on_pick: impl Fn(Pick) + 'static, on_hide: impl Fn() + 'static) {
        if self.picker.get().is_some() {
            return;
        }
        let picker = create(self.chat_id.clone(), on_pick, || {}, true);
        let header = adw::HeaderBar::builder()
            .title_widget(&picker.search)
            .build();
        picker.search.set_hexpand(true);
        self.root.add_top_bar(&header);

        picker.content.append(&picker.stack);
        picker.content.append(&picker.tabs);
        picker.content.set_margin_start(MARGIN);
        picker.content.set_margin_end(MARGIN);
        picker.content.set_margin_bottom(MARGIN);
        // It may stay open for hours: dozens of stickers move only under the pointer.
        set_resting(&picker.content, true);
        let pointer = gtk::EventControllerMotion::new();
        let (entered, left) = (picker.content.downgrade(), picker.content.downgrade());
        pointer.connect_enter(move |_, _, _| {
            if let Some(content) = entered.upgrade() {
                set_resting(&content, false);
            }
        });
        pointer.connect_leave(move |_| {
            if let Some(content) = left.upgrade() {
                set_resting(&content, true);
            }
        });
        picker.content.add_controller(pointer);

        let overlay = gtk::Overlay::builder().child(&picker.content).build();
        overlay.add_overlay(&self.note);
        self.root.set_content(Some(&overlay));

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

/// Adds the panel's breakpoint: below it the panel is collapsed and a popover takes over.
pub fn add_breakpoint(
    window: &adw::ApplicationWindow,
    panel: &adw::OverlaySplitView,
) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(collapse_condition(preferences::SIDEBAR_WIDTH));
    collapse_in(&breakpoint, panel);
    window.add_breakpoint(breakpoint.clone());
    breakpoint
}

/// The panel needs the same room beside a chat list of any width.
pub fn collapse_condition(sidebar_width: i32) -> adw::BreakpointCondition {
    adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        f64::from(sidebar_width + COLLAPSE_CONTENT_WIDTH),
        adw::LengthUnit::Sp,
    )
}

/// Only one breakpoint applies at a time: every narrower window breakpoint must collapse
/// the panel too, or its hidden width adds to the window's minimum width. A collapsed
/// split view still holds its content to the sidebar's minimum width, so that drops to 0.
pub fn collapse_in(breakpoint: &adw::Breakpoint, panel: &adw::OverlaySplitView) {
    breakpoint.add_setter(panel, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(panel, "min-sidebar-width", Some(&0.0_f64.to_value()));
}
