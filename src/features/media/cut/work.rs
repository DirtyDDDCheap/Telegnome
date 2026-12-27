//! The progress of a video that is being written, as a bar.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk::{self, glib, prelude::*};

use crate::libs::video_edit::Progress;

const TICK: Duration = Duration::from_millis(100);

pub struct Work {
    pub bar: gtk::ProgressBar,
    progress: RefCell<Option<Arc<Progress>>>,
}

impl Work {
    pub fn new() -> Rc<Self> {
        let bar = gtk::ProgressBar::builder()
            .show_text(true)
            .text(gettext("Preparing the video…"))
            .valign(gtk::Align::Center)
            .margin_start(24)
            .margin_end(24)
            .focusable(true)
            .build();
        Rc::new(Self {
            bar,
            progress: RefCell::default(),
        })
    }

    /// The bar has to be shown already: Escape works only with a focus somewhere in the dialog.
    pub fn start(&self) -> Arc<Progress> {
        let progress = Arc::<Progress>::default();
        self.progress.replace(Some(progress.clone()));
        self.bar.set_fraction(0.0);
        self.bar.grab_focus();
        let (bar, shown) = (self.bar.downgrade(), Arc::downgrade(&progress));
        glib::timeout_add_local(TICK, move || {
            let (Some(bar), Some(progress)) = (bar.upgrade(), shown.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if progress.is_cancelled() {
                return glib::ControlFlow::Break;
            }
            bar.set_fraction(progress.done());
            glib::ControlFlow::Continue
        });
        progress
    }

    /// Whether there was something to stop.
    pub fn stop(&self) -> bool {
        let progress = self.progress.take();
        if let Some(progress) = &progress {
            progress.cancel();
        }
        progress.is_some()
    }
}
