//! The width of the chat list and the point at which the window shows one pane.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::{adw, gtk};

use crate::components::pane_resize::PaneResize;
use crate::features::picker::dock::PanelBreakpoint;
use crate::modules::preferences::{self, SIDEBAR_WIDTH};

const MAX_WIDTH: i32 = 520;
/// The narrowest chat beside the list; with less, the window shows one pane.
const MIN_CONTENT_WIDTH: i32 = 304;

pub fn collapse_condition(sidebar_width: i32) -> adw::BreakpointCondition {
    adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        f64::from(sidebar_width + MIN_CONTENT_WIDTH),
        adw::LengthUnit::Sp,
    )
}

pub fn install(
    split: &adw::OverlaySplitView,
    content: &gtk::Overlay,
    collapse: adw::Breakpoint,
    collapse_panel: Rc<PanelBreakpoint>,
) {
    let pane = PaneResize {
        split: split.clone(),
        label: gettext("Chat list width"),
        default: SIDEBAR_WIDTH,
        min: None,
        max: MAX_WIDTH,
        min_content: MIN_CONTENT_WIDTH,
        on_width: Box::new(move |width| {
            collapse.set_condition(Some(&collapse_condition(width)));
            collapse_panel.set_sidebar_width(width);
        }),
        save: |width| {
            preferences::update(|preferences| preferences.sidebar_width = width);
        },
    };
    pane.install(content, preferences::load().sidebar_width);
}
