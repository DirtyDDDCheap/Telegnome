//! A swipe to the right that goes back, with a mark that tells when it is far enough.

use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::*;

use super::{Swiped, Way, install as install_swipe, is_over_wide_content};

const ENOUGH: f64 = 120.0;

struct Back<C, B> {
    area: gtk::glib::WeakRef<gtk::Widget>,
    mark: gtk::Image,
    can_go: C,
    on_back: B,
    is_enough: Cell<bool>,
}

/// `stage` shows the mark; `area` is what the fingers have to be over.
pub fn install(
    area: &impl IsA<gtk::Widget>,
    stage: &gtk::Overlay,
    can_go: impl Fn() -> bool + 'static,
    on_back: impl Fn() + 'static,
) {
    let mark = gtk::Image::builder()
        .icon_name("ggram-back-symbolic")
        .css_classes(["swipe-mark"])
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .margin_start(16)
        .can_target(false)
        .visible(false)
        .build();
    stage.add_overlay(&mark);
    let back = Back {
        area: area.upcast_ref::<gtk::Widget>().downgrade(),
        mark,
        can_go,
        on_back,
        is_enough: Cell::default(),
    };
    install_swipe(area, back);
}

impl<C: Fn() -> bool, B: Fn()> Swiped for Back<C, B> {
    fn begin(&self, way: Way, x: f64, y: f64) -> bool {
        way == Way::Right
            && (self.can_go)()
            && self
                .area
                .upgrade()
                .is_some_and(|area| !is_over_wide_content(&area, x, y))
    }

    fn moved(&self, offset: f64) {
        let is_enough = offset >= ENOUGH;
        self.is_enough.set(is_enough);
        show_mark(&self.mark, offset / ENOUGH, is_enough);
    }

    fn end(&self) {
        self.mark.set_visible(false);
        if self.is_enough.replace(false) {
            (self.on_back)();
        }
    }
}

pub fn show_mark(mark: &gtk::Image, progress: f64, is_enough: bool) {
    mark.set_opacity(progress.clamp(0.0, 1.0));
    mark.set_visible(true);
    if is_enough {
        mark.add_css_class("enough");
    } else {
        mark.remove_css_class("enough");
    }
}
