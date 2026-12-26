//! Takes a photo with the webcam. The camera is on only while the dialog is open.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use relm4::gtk::{gdk, glib};
use relm4::{adw, gtk};

use super::paste;
use crate::components::widgets::KEEP_OPEN_CLASS;
use crate::libs::camera::{self, Camera, Frame};
use crate::libs::paths;

const JPEG_QUALITY: &str = "92";

pub fn present(parent: &impl IsA<gtk::Widget>, on_photo: impl Fn(PathBuf) + 'static) {
    // Mirrored like a real mirror; the photo itself is not.
    let picture = gtk::Picture::builder()
        .css_classes(["camera-picture"])
        .content_fit(gtk::ContentFit::Contain)
        .vexpand(true)
        .build();
    let failure = adw::StatusPage::builder()
        .icon_name("ggram-camera-symbolic")
        .title(gettext("No Picture"))
        .build();
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&adw::Spinner::new(), Some("starting"));
    stack.add_named(&picture, Some("picture"));
    stack.add_named(&failure, Some("failure"));

    let shutter = gtk::Button::builder()
        .icon_name("ggram-camera-symbolic")
        .tooltip_text(gettext("Take Photo"))
        .css_classes(["suggested-action", "circular", "camera-shutter"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(16)
        .sensitive(false)
        .build();
    shutter.update_property(&[gtk::accessible::Property::Label(&gettext("Take Photo"))]);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&stack));
    view.add_bottom_bar(&shutter);
    let dialog = adw::Dialog::builder()
        .title(gettext("Camera"))
        .content_width(640)
        .content_height(520)
        .child(&view)
        .default_widget(&shutter)
        .build();
    dialog.add_css_class(KEEP_OPEN_CLASS);

    let fail = {
        let (stack, shutter) = (stack.clone(), shutter.clone());
        move |text: String| {
            failure.set_description(Some(&glib::markup_escape_text(&text)));
            stack.set_visible_child_name("failure");
            shutter.set_sensitive(false);
        }
    };

    let last: Rc<RefCell<Option<Frame>>> = Rc::default();
    let (closing, frame, failed) = (dialog.clone(), last.clone(), fail.clone());
    shutter.connect_clicked(move |_| {
        let Some(frame) = frame.take() else {
            return;
        };
        match save(&frame) {
            Ok(path) => {
                closing.close();
                on_photo(path);
            }
            Err(error) => failed(error),
        }
    });

    let (sender, receiver) = relm4::channel::<Frame>();
    let (camera, is_closed) = (
        Rc::new(RefCell::new(None::<Camera>)),
        Rc::new(std::cell::Cell::new(false)),
    );
    let (stopping, closed) = (camera.clone(), is_closed.clone());
    dialog.connect_closed(move |_| {
        closed.set(true);
        stopping.take();
    });

    relm4::spawn_local(async move {
        let started = match camera::request_access().await {
            // The user may close the dialog while the desktop asks.
            Ok(_) if is_closed.get() => return,
            Ok(remote) => Camera::start(remote, move |frame| sender.emit(frame), fail.clone()),
            Err(error) => Err(error),
        };
        match started {
            Ok(started) => *camera.borrow_mut() = Some(started),
            Err(error) => return fail(error),
        }

        while let Some(frame) = receiver.recv().await {
            if is_closed.get() {
                return;
            }
            picture.set_paintable(Some(&texture(&frame)));
            if last.borrow_mut().replace(frame).is_none() {
                stack.set_visible_child_name("picture");
                shutter.set_sensitive(true);
            }
        }
    });
    dialog.present(Some(parent));
}

fn texture(frame: &Frame) -> gdk::MemoryTexture {
    gdk::MemoryTexture::new(
        frame.width,
        frame.height,
        gdk::MemoryFormat::R8g8b8,
        &frame.bytes,
        frame.stride,
    )
}

fn save(frame: &Frame) -> Result<PathBuf, String> {
    let path = paths::new_cache_file(paste::DIRECTORY, "jpg").map_err(|error| error.to_string())?;
    Pixbuf::from_bytes(
        &frame.bytes,
        Colorspace::Rgb,
        false,
        8,
        frame.width,
        frame.height,
        frame.stride as i32,
    )
    .savev(&path, "jpeg", &[("quality", JPEG_QUALITY)])
    .map_err(|error| error.to_string())?;
    Ok(path)
}
