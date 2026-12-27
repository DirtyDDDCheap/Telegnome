use gettextrs::{gettext, ngettext};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};

use super::attach::{self, ALBUM_MAX, Attachments, is_photo};
use super::caption::Caption;
use super::paste;
use super::send_menu::{self, Ways};
use crate::components::crop::{self, Crop, Purpose};
use crate::components::widgets::ask_before_closing;
use crate::features::media;
use crate::libs::format::format_file_size;
use crate::modules::delivery::Delivery;

/// Twice the largest tile, so it stays sharp on HiDPI screens.
const DECODE_MAX: (i32, i32) = (720, 560);
/// Tile heights in rows of one, two and three images.
const TILE_HEIGHTS: [i32; 3] = [280, 170, 120];
/// A single image is lower in windows below this height, so that the options fit under it.
const ROOMY_WINDOW: i32 = 720;
const SINGLE_MIN_HEIGHT: i32 = 140;

/// The files about to be sent. The widgets' handlers hold it weakly, the dialog strongly.
struct Preview {
    dialog: glib::WeakRef<adw::Dialog>,
    parent: glib::WeakRef<gtk::Widget>,
    items: RefCell<Vec<Item>>,
    images: gtk::Box,
    files: gtk::Box,
    compress: adw::SwitchRow,
    group: adw::SwitchRow,
    hide: adw::SwitchRow,
    caption: Caption,
}

struct Item {
    /// The file to send: the picked one, or a cropped copy.
    path: PathBuf,
    source: PathBuf,
    crop: Option<Crop>,
    /// Set for images.
    picture: Option<gtk::Picture>,
    /// The image's tile or the file's row.
    widget: gtk::Widget,
}

/// Shows the picked files before they are sent; Enter sends them. Previewed are the images (decoded on a worker thread) in
/// the albums they go out in, the name and size of other files, the caption and, for images,
/// whether to compress and group them. More files can be added or pasted.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    paths: Vec<PathBuf>,
    ways: Option<Ways>,
    on_send: impl Fn(Attachments, Delivery) + 'static,
) {
    let vertical = |spacing| gtk::Box::new(gtk::Orientation::Vertical, spacing);
    let page = vertical(12);
    page.set_margin_top(12);
    page.set_margin_bottom(8);
    page.set_margin_start(16);
    page.set_margin_end(16);

    let compress = adw::SwitchRow::builder().active(true).build();
    let group = adw::SwitchRow::builder()
        .title(gettext("Group Images"))
        .active(true)
        .build();
    let hide = adw::SwitchRow::builder()
        .title(gettext("Hide with Spoiler"))
        .build();
    // A file can't be hidden.
    compress
        .bind_property("active", &hide, "sensitive")
        .sync_create()
        .build();
    let send = icon_button("ggram-send-symbolic", &gettext("Send"));
    send.add_css_class("send-button");
    let enter = send.downgrade();
    let caption = Caption::new(move || {
        if let Some(send) = enter.upgrade() {
            send.emit_clicked();
        }
    });
    let add = adw::ButtonRow::builder()
        .title(gettext("Add Files"))
        .start_icon_name("list-add-symbolic")
        .build();
    let options = adw::PreferencesGroup::new();
    options.add(&compress);
    options.add(&group);
    options.add(&hide);
    options.add(&add);

    let header = adw::HeaderBar::new();
    header.pack_end(&send);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    // Below the scrolling part, so that it stays in view while it grows.
    let caption_group = adw::PreferencesGroup::builder()
        .margin_top(4)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    caption_group.add(&caption.row);
    let content = vertical(0);
    content.append(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .vexpand(true)
            .css_classes(["undershoot-bottom"])
            .child(&page)
            .build(),
    );
    content.append(&caption_group);
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .content_width(400)
        .child(&toolbar)
        .default_widget(&send)
        .focus_widget(&caption.view)
        .build();
    caption.take_typing_of(&dialog);

    let preview = Rc::new(Preview {
        dialog: dialog.downgrade(),
        parent: parent.upcast_ref::<gtk::Widget>().downgrade(),
        items: RefCell::default(),
        images: vertical(12),
        files: vertical(8),
        compress,
        group,
        hide,
        caption,
    });
    page.append(&preview.images);
    page.append(&preview.files);
    page.append(&options);

    let weak = Rc::downgrade(&preview);
    preview.group.connect_active_notify(move |_| {
        if let Some(preview) = weak.upgrade() {
            preview.arrange();
        }
    });
    let weak = Rc::downgrade(&preview);
    add.connect_activated(move |button| {
        let weak = weak.clone();
        attach::pick_files(button, move |paths| {
            if let Some(preview) = weak.upgrade() {
                preview.add(paths);
            }
        });
    });
    dialog.add_controller(paste_shortcut(&preview));

    let sending = preview.clone();
    let on_send = Rc::new(move |delivery| {
        on_send(sending.attachments(), delivery);
        sending.close();
    });
    send_menu::install(&send, move || ways, {
        let on_send = on_send.clone();
        move |delivery| on_send(delivery)
    });
    send.connect_clicked(move |_| on_send(Delivery::Now));

    let weak = Rc::downgrade(&preview);
    ask_before_closing(&dialog, move || {
        weak.upgrade().map(|preview| preview.discard_question())
    });

    preview.add(paths);
    dialog.present(Some(parent));
}

fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .css_classes(["circular"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Ctrl+V adds images and files wherever the focus is; text still goes to the caption.
fn paste_shortcut(preview: &Rc<Preview>) -> gtk::ShortcutController {
    let weak = Rc::downgrade(preview);
    let action = gtk::CallbackAction::new(move |widget, _| {
        let clipboard = widget.clipboard();
        let Some(offer) = paste::offer(&clipboard) else {
            return glib::Propagation::Proceed;
        };
        let (weak, widget) = (weak.clone(), widget.clone());
        glib::spawn_future_local(async move {
            let paths = paste::read(&clipboard, offer).await.unwrap_or_default();
            match weak.upgrade() {
                Some(preview) if !paths.is_empty() => preview.add(paths),
                _ => widget.error_bell(),
            }
        });
        glib::Propagation::Stop
    });
    let controller = gtk::ShortcutController::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>v"),
        Some(action),
    ));
    controller
}

impl Preview {
    fn add(self: &Rc<Self>, paths: Vec<PathBuf>) {
        for path in paths {
            let remove = icon_button("ggram-close-symbolic", &gettext("Remove"));
            let picture = is_photo(&path).then(|| {
                let picture = gtk::Picture::new();
                load_picture(&picture, &path);
                picture
            });
            let edit = icon_button("ggram-crop-symbolic", &gettext("Crop"));
            let widget = match &picture {
                Some(picture) => image_tile(picture, &edit, &remove),
                None => file_row(&path, &remove),
            };

            let (weak, target) = (Rc::downgrade(self), widget.downgrade());
            remove.connect_clicked(move |_| {
                if let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) {
                    preview.remove(&target);
                }
            });
            let (weak, target) = (Rc::downgrade(self), widget.downgrade());
            edit.connect_clicked(move |_| {
                if let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) {
                    preview.crop(&target);
                }
            });
            self.items.borrow_mut().push(Item {
                source: path.clone(),
                crop: None,
                path,
                picture,
                widget,
            });
        }
        self.arrange();
        self.caption.view.grab_focus();
    }

    /// Cropping again starts from the picked file, so nothing is lost.
    fn crop(self: &Rc<Self>, widget: &gtk::Widget) {
        let items = self.items.borrow();
        let Some(item) = items.iter().find(|item| item.widget == *widget) else {
            return;
        };
        let (weak, target) = (Rc::downgrade(self), widget.downgrade());
        crop::present(
            widget,
            item.source.clone(),
            Purpose::Picture,
            item.crop,
            move |cropped| {
                let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) else {
                    return;
                };
                let Some(cropped) = cropped else {
                    target.error_bell();
                    return;
                };
                let mut items = preview.items.borrow_mut();
                let item = items.iter_mut().find(|item| item.widget == target);
                if let Some(item) = item {
                    (item.path, item.crop) = (cropped.path, cropped.crop);
                    if let Some(picture) = &item.picture {
                        load_picture(picture, &item.path);
                    }
                }
                drop(items);
                // Enter sends right after cropping.
                preview.caption.view.grab_focus();
            },
        );
    }

    fn remove(&self, widget: &gtk::Widget) {
        self.items
            .borrow_mut()
            .retain(|item| item.widget != *widget);
        if self.items.borrow().is_empty() {
            self.close();
        } else {
            self.arrange();
            self.caption.view.grab_focus();
        }
    }

    fn close(&self) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.force_close();
        }
    }

    fn discard_question(&self) -> (String, String) {
        let items = self.items.borrow();
        let count = items.len();
        let heading = if items.iter().all(|item| item.picture.is_some()) {
            ngettext("Discard Image?", "Discard {count} Images?", count as u32)
        } else {
            ngettext("Discard File?", "Discard {count} Files?", count as u32)
        };
        let body = ngettext("It won't be sent.", "They won't be sent.", count as u32);
        (heading.replace("{count}", &count.to_string()), body)
    }

    fn single_height(&self) -> i32 {
        let window = self.parent.upgrade().and_then(|parent| parent.root());
        let missing = window.map_or(0, |window| (ROOMY_WINDOW - window.height()).max(0));
        (TILE_HEIGHTS[0] - missing).max(SINGLE_MIN_HEIGHT)
    }

    /// Puts the tiles in rows again, one block per album, and updates the title and options.
    fn arrange(&self) {
        let items = self.items.borrow();
        for item in items.iter() {
            if let Some(parent) = item.widget.parent().and_downcast::<gtk::Box>() {
                parent.remove(&item.widget);
            }
        }
        for container in [&self.images, &self.files] {
            while let Some(child) = container.first_child() {
                container.remove(&child);
            }
        }

        let (images, files): (Vec<_>, Vec<_>) =
            items.iter().partition(|item| item.picture.is_some());
        let block = if self.group.is_active() {
            ALBUM_MAX
        } else {
            images.len().max(1)
        };
        for album in images.chunks(block) {
            self.images.append(&album_rows(album));
        }
        // A single image shows whole; tiles are filled.
        let fit = if images.len() == 1 {
            gtk::ContentFit::Contain
        } else {
            gtk::ContentFit::Cover
        };
        if let [only] = images[..] {
            only.widget.set_height_request(self.single_height());
        }
        for picture in images.iter().filter_map(|item| item.picture.as_ref()) {
            picture.set_content_fit(fit);
        }
        for file in &files {
            self.files.append(&file.widget);
        }

        self.images.set_visible(!images.is_empty());
        self.files.set_visible(!files.is_empty());
        self.compress.set_visible(!images.is_empty());
        self.compress.set_title(&ngettext(
            "Compress Image",
            "Compress Images",
            images.len() as u32,
        ));
        self.group.set_visible(images.len() > 1);
        self.hide.set_visible(!images.is_empty());
        if let Some(dialog) = self.dialog.upgrade() {
            let count = items.len();
            let title = if files.is_empty() {
                ngettext("{count} Image", "{count} Images", count as u32)
            } else {
                ngettext("{count} File", "{count} Files", count as u32)
            };
            dialog.set_title(&title.replace("{count}", &count.to_string()));
        }
    }

    fn attachments(&self) -> Attachments {
        let items = self.items.borrow();
        let (images, files): (Vec<_>, Vec<_>) =
            items.iter().partition(|item| item.picture.is_some());
        let paths = |items: Vec<&Item>| items.iter().map(|item| item.path.clone()).collect();
        Attachments {
            images: paths(images),
            files: paths(files),
            caption: self.caption.text.get(),
            as_photos: self.compress.is_active(),
            is_grouped: self.group.is_active(),
            is_hidden: self.hide.is_active(),
        }
    }
}

/// Rows of three, with rows of two first for what is left over.
fn album_rows(items: &[&Item]) -> gtk::Box {
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let mut rest = items;
    while !rest.is_empty() {
        let columns = match rest.len() {
            1 => 1,
            count if count % 3 == 0 => 3,
            _ => 2,
        };
        let (row_items, others) = rest.split_at(columns);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_homogeneous(true);
        for item in row_items {
            item.widget.set_height_request(TILE_HEIGHTS[columns - 1]);
            row.append(&item.widget);
        }
        rows.append(&row);
        rest = others;
    }
    rows
}

fn image_tile(picture: &gtk::Picture, edit: &gtk::Button, remove: &gtk::Button) -> gtk::Widget {
    let buttons = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(4)
        .margin_end(4)
        .build();
    for button in [edit, remove] {
        button.add_css_class("osd");
        buttons.append(button);
    }

    // Overlay children aren't measured: the row sets the tile's size, not the picture.
    let tile = gtk::Overlay::builder()
        .child(&gtk::Box::default())
        .hexpand(true)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["card"])
        .build();
    tile.add_overlay(picture);
    tile.add_overlay(&buttons);
    tile.upcast()
}

fn load_picture(picture: &gtk::Picture, path: &Path) {
    let (widget, file) = (picture.clone(), path.to_string_lossy().into_owned());
    glib::spawn_future_local(async move {
        if let Some(texture) = media::decode_fit(file, DECODE_MAX).await {
            widget.set_paintable(Some(&texture));
        }
    });
}

fn file_row(path: &Path, remove: &gtk::Button) -> gtk::Widget {
    let file_name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let name = gtk::Label::builder()
        .label(file_name)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .xalign(0.0)
        .build();
    name.add_css_class("heading");
    let bytes: i64 =
        std::fs::metadata(path).map_or(0, |meta| meta.len().try_into().unwrap_or_default());
    let size = gtk::Label::builder()
        .label(format_file_size(bytes))
        .xalign(0.0)
        .build();
    size.add_css_class("dim-label");
    let info = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .build();
    info.append(&name);
    info.append(&size);

    remove.add_css_class("flat");
    remove.set_valign(gtk::Align::Center);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&info);
    row.append(remove);
    row.upcast()
}
