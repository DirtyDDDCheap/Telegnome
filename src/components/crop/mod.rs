//! Crops, turns and mirrors a picture before it is sent or becomes a profile photo.

mod geometry;
mod render;
mod view;

use crate::components::widgets::ask_before_discarding;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{adw, gtk};

pub use render::{Crop, DIRECTORY};
pub use view::CropView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A square with a circle in it, as Telegram shows it.
    ProfilePhoto,
    Picture,
}

/// A cropped picture. `crop` is `None` and `path` the original when nothing was changed.
pub struct Cropped {
    pub path: PathBuf,
    pub crop: Option<Crop>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ratio {
    Free,
    Original,
    Sides(u8, u8),
}

impl Ratio {
    const ALL: [Ratio; 9] = [
        Ratio::Free,
        Ratio::Original,
        Ratio::Sides(1, 1),
        Ratio::Sides(4, 3),
        Ratio::Sides(3, 2),
        Ratio::Sides(16, 9),
        Ratio::Sides(3, 4),
        Ratio::Sides(2, 3),
        Ratio::Sides(9, 16),
    ];

    fn label(self) -> String {
        match self {
            Ratio::Free => gettext("Free"),
            Ratio::Original => gettext("Original"),
            Ratio::Sides(1, 1) => gettext("Square"),
            Ratio::Sides(width, height) => format!("{width}:{height}"),
        }
    }

    /// The same shape on its side.
    fn turned(self) -> Self {
        match self {
            Ratio::Sides(width, height) => Ratio::Sides(height, width),
            _ => self,
        }
    }
}

/// Asks for a picture and crops it to a profile photo. `on_done` gets `None` when it can't be
/// read; it isn't called when the user changes their mind.
pub fn pick_profile_photo(
    anchor: &impl IsA<gtk::Widget>,
    on_done: impl Fn(Option<PathBuf>) + 'static,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Images")));
    for mime in ["image/jpeg", "image/png", "image/webp"] {
        filter.add_mime_type(mime);
    }
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Change Photo"))
        .default_filter(&filter)
        .modal(true)
        .build();
    let window = anchor.root().and_downcast::<gtk::Window>();
    let anchor = anchor.clone();
    dialog.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Some(path) = result.ok().and_then(|file| file.path()) {
            present(&anchor, path, Purpose::ProfilePhoto, None, move |cropped| {
                on_done(cropped.map(|cropped| cropped.path));
            });
        }
    });
}

/// `last` is an earlier crop of the same picture. `on_done` gets `None` when the picture can't
/// be read or saved; it isn't called when the dialog is cancelled.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    source: PathBuf,
    purpose: Purpose,
    last: Option<Crop>,
    on_done: impl Fn(Option<Cropped>) + 'static,
) {
    let is_profile = purpose == Purpose::ProfilePhoto;
    let view = CropView::new(is_profile);
    view.update_property(&[
        gtk::accessible::Property::Label(&gettext("Crop Frame")),
        gtk::accessible::Property::Description(&gettext(
            "The arrow keys move the frame, with Shift they resize it",
        )),
    ]);

    let done = gtk::Button::builder()
        .label(gettext("Done"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&done);

    let tools = tools(&view, !is_profile, || {});
    tools.set_sensitive(false);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&view));
    toolbar.add_bottom_bar(&tools);
    let dialog = adw::Dialog::builder()
        .title(gettext("Crop Photo"))
        .content_width(640)
        .content_height(640)
        .child(&toolbar)
        .default_widget(&done)
        .focus_widget(&view)
        .build();
    // Empty until the picture shows.
    let shown_first = Rc::new(Cell::new(None::<Crop>));
    let (first, cropped) = (shown_first.clone(), view.downgrade());
    ask_before_discarding(&dialog, move || {
        let now = cropped.upgrade().map(|view| view.crop());
        first.get().is_some() && first.get() != now
    });

    let on_done = Rc::new(on_done);
    let (cropped, closing) = (view.clone(), dialog.downgrade());
    let (path, finish) = (source.clone(), on_done.clone());
    done.connect_clicked(move |button| {
        button.set_sensitive(false);
        let (path, finish, closing) = (path.clone(), finish.clone(), closing.clone());
        let crop = cropped.crop();
        let is_untouched = !is_profile && cropped.is_untouched();
        relm4::spawn_local(async move {
            let result = if is_untouched {
                Some(Cropped { path, crop: None })
            } else {
                let saved = gio::spawn_blocking(move || render::save(&path, crop, is_profile));
                let saved = saved.await.ok().flatten();
                saved.map(|path| Cropped {
                    path,
                    crop: Some(crop),
                })
            };
            if let Some(dialog) = closing.upgrade() {
                dialog.force_close();
            }
            finish(result);
        });
    });

    let closing = dialog.downgrade();
    relm4::spawn_local(async move {
        let texture = gio::spawn_blocking(move || render::shown(&source)).await;
        // The user may close the dialog while the picture loads.
        let Some(dialog) = closing.upgrade() else {
            return;
        };
        match texture.ok().flatten() {
            Some(texture) => {
                view.show(&texture, (texture.width(), texture.height()), last);
                shown_first.set(Some(view.crop()));
                tools.set_sensitive(true);
                done.set_sensitive(true);
            }
            None => {
                dialog.force_close();
                on_done(None);
            }
        }
    });
    dialog.present(Some(parent));
}

/// The buttons that turn and mirror the picture, the frame's proportions, and Reset.
pub fn tools(view: &CropView, has_ratios: bool, on_reset: impl Fn() + 'static) -> gtk::Box {
    let tools = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::Center)
        .margin_top(8)
        .margin_bottom(12)
        .build();
    let turn = tool("object-rotate-right-symbolic", &gettext("Rotate"));
    let mirror = tool("object-flip-horizontal-symbolic", &gettext("Mirror"));
    let reset = tool("edit-undo-symbolic", &gettext("Reset"));
    let labels = Ratio::ALL.map(Ratio::label);
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let ratios = gtk::DropDown::from_strings(&labels);
    ratios.set_tooltip_text(Some(&gettext("Proportions")));
    ratios.update_property(&[gtk::accessible::Property::Label(&gettext("Proportions"))]);
    ratios.set_visible(has_ratios);
    for widget in [
        turn.upcast_ref::<gtk::Widget>(),
        mirror.upcast_ref(),
        ratios.upcast_ref(),
        reset.upcast_ref(),
    ] {
        tools.append(widget);
    }

    let shown = view.clone();
    let picked = ratios.connect_selected_notify(move |ratios| {
        match Ratio::ALL.get(ratios.selected() as usize) {
            Some(Ratio::Original) => {
                let (width, height) = shown.picture();
                shown.set_ratio(Some(width / height));
            }
            Some(Ratio::Sides(width, height)) => {
                shown.set_ratio(Some(f64::from(*width) / f64::from(*height)));
            }
            Some(Ratio::Free) | None => shown.free_ratio(),
        }
    });
    let picked = Rc::new(picked);

    let (shown, list, handler) = (view.clone(), ratios.clone(), picked.clone());
    turn.connect_clicked(move |_| {
        shown.turn();
        // The frame turned already, only its name is another now.
        let ratio = Ratio::ALL.get(list.selected() as usize).copied();
        let turned = ratio.map(Ratio::turned);
        if let Some(index) = Ratio::ALL.iter().position(|ratio| Some(*ratio) == turned) {
            list.block_signal(&handler);
            list.set_selected(index as u32);
            list.unblock_signal(&handler);
        }
    });
    let shown = view.clone();
    mirror.connect_clicked(move |_| shown.mirror());
    let (shown, list) = (view.clone(), ratios.clone());
    reset.connect_clicked(move |_| {
        if has_ratios {
            list.set_selected(0);
            shown.set_ratio(None);
        }
        shown.reset();
        on_reset();
    });
    tools
}

fn tool(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .css_classes(["flat", "circular"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}
