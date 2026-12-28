use gettextrs::{gettext, ngettext};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{adw, gtk};
use tdlib_rs::types::FormattedText;

use super::attach::{self, ALBUM_MAX, Attachments, Medium, is_photo, is_video};
use super::caption::Caption;
use super::paste;
use super::send_menu::{self, Ways};
use super::tray::{Entry, Tray};
use crate::components::widgets::{ask_before_closing, refit};
use crate::features::media;
use crate::features::media::cut::{self, Cut};
use crate::features::message_effect::chooser::Offer;
use crate::features::photo_editor::{self, Edit};
use crate::libs::emoji::as_picture;
use crate::libs::format::{format_duration, format_file_size};
use crate::libs::video_clip::VideoClip;
use crate::modules::delivery::Delivery;

/// Twice the largest picture, so that it stays sharp on HiDPI screens.
const DECODE_LARGE: (i32, i32) = (1920, 1600);
/// The same for pictures that share a row: many large ones would take a lot of memory.
const DECODE_SMALL: (i32, i32) = (960, 960);
const MAX_LARGE: usize = 3;
/// The dialog is as wide as lets all pictures be seen at once, within these.
const MIN_WIDTH: i32 = 660;
const MAX_WIDTH: i32 = 960;
const WIDTH_STEP: usize = 16;
const MIN_PICTURE_HEIGHT: i32 = 140;
/// What stays free of the window around the dialog.
const AROUND: i32 = 48;
const MARGIN: i32 = 16;
const CHIP_CLASS: &str = "media-chip";

/// The files about to be sent. The widgets' handlers hold it weakly, the dialog strongly.
struct Preview {
    dialog: glib::WeakRef<adw::Dialog>,
    parent: glib::WeakRef<gtk::Widget>,
    items: RefCell<Vec<Item>>,
    tray: Tray,
    /// Everything but the pictures and files.
    others: [gtk::Widget; 2],
    options: Options,
    caption: Caption,
    caption_group: adw::PreferencesGroup,
}

/// How pictures and videos go: the lines of the header's menu.
struct Options {
    button: gtk::MenuButton,
    menu: gio::Menu,
    compress: gio::SimpleAction,
    group: gio::SimpleAction,
    hide: gio::SimpleAction,
    text_above: gio::SimpleAction,
}

impl Options {
    const GROUP: &str = "attachments";

    fn new() -> Self {
        let button = gtk::MenuButton::builder()
            .icon_name("ggram-more-symbolic")
            .tooltip_text(gettext("Options"))
            .css_classes(["circular", "send-options"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&gettext("Options"))]);
        let menu = gio::Menu::new();
        button.set_menu_model(Some(&menu));
        let option =
            |name, is_on: bool| gio::SimpleAction::new_stateful(name, None, &is_on.to_variant());
        let actions = gio::SimpleActionGroup::new();
        let options = Self {
            button,
            menu,
            compress: option("compress", true),
            group: option("group", true),
            hide: option("hide", false),
            text_above: option("text-above", false),
        };
        for action in [
            &options.compress,
            &options.group,
            &options.hide,
            &options.text_above,
        ] {
            actions.add_action(action);
        }
        options
            .button
            .insert_action_group(Self::GROUP, Some(&actions));
        options
    }

    fn is_on(action: &gio::SimpleAction) -> bool {
        action.state().and_then(|state| state.get()) == Some(true)
    }

    fn name(&self, images: u32, videos: u32) {
        let compress = if videos == 0 {
            ngettext("Compress Image", "Compress Images", images)
        } else if videos == images {
            ngettext("Send as Video", "Send as Videos", images)
        } else {
            gettext("Send as Photos and Videos")
        };
        let group = if videos == 0 {
            gettext("Group Images")
        } else {
            gettext("Group Media")
        };
        self.menu.remove_all();
        for (label, action) in [
            (compress, &self.compress),
            (group, &self.group),
            (gettext("Hide with Spoiler"), &self.hide),
            (gettext("Text Above Media"), &self.text_above),
        ] {
            let action = format!("{}.{}", Self::GROUP, action.name());
            self.menu.append(Some(&label), Some(&action));
        }
        self.group.set_enabled(images > 1);
        self.button.set_visible(images > 0);
    }
}

struct Item {
    /// The file to send: the picked one, or an edited copy.
    path: PathBuf,
    source: PathBuf,
    edit: Option<Edit>,
    cut: Option<Cut>,
    /// Set for images and videos.
    picture: Option<gtk::Picture>,
    /// The size that an image was asked for at, once it was.
    decoded: Option<(i32, i32)>,
    is_video: bool,
    /// The image's tile or the file's row.
    widget: gtk::Widget,
}

/// Shows the picked files before they are sent; Enter sends them. Pictures lie as the chat will
/// show them, in an order that the user can change. More files can be added or pasted. The
/// caption starts as `text`.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    paths: Vec<PathBuf>,
    text: &FormattedText,
    ways: Option<Ways>,
    effects: &Offer,
    on_send: impl Fn(Attachments, Delivery) + 'static,
) {
    let vertical = |spacing| gtk::Box::new(gtk::Orientation::Vertical, spacing);
    let page = vertical(12);
    page.set_margin_top(12);
    page.set_margin_bottom(12);
    page.set_margin_start(MARGIN);
    page.set_margin_end(MARGIN);

    let send = icon_button("ggram-send-symbolic", &gettext("Send"));
    send.add_css_class("send-button");
    let enter = send.downgrade();
    let caption = Caption::new(move || {
        if let Some(send) = enter.upgrade() {
            send.emit_clicked();
        }
    });
    let options = Options::new();
    let add = icon_button("list-add-symbolic", &gettext("Add Files"));
    let header = adw::HeaderBar::new();
    let badge = gtk::Label::builder()
        .css_classes(["effect-badge"])
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .can_target(false)
        .visible(false)
        .build();
    let send_place = gtk::Overlay::builder().child(&send).build();
    send_place.add_overlay(&badge);
    let effects = effects.another(move |effect| {
        badge.set_visible(effect.is_some());
        badge.set_label(&effect.map(|it| as_picture(&it.emoji)).unwrap_or_default());
    });
    header.pack_end(&send_place);
    header.pack_end(&add);
    header.pack_end(&options.button);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    // Below the scrolling part, so that it stays in view while it grows.
    let caption_group = adw::PreferencesGroup::builder()
        .margin_start(MARGIN)
        .margin_end(MARGIN)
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
        .content_width(MIN_WIDTH)
        .child(&toolbar)
        .default_widget(&send)
        .focus_widget(&caption.view)
        .build();
    caption.text.set(text);
    caption.take_typing_of(&dialog);

    let preview = Rc::new_cyclic(|weak: &Weak<Preview>| {
        let weak = weak.clone();
        let tray = Tray::new(move |moved, target, is_after| {
            if let Some(preview) = weak.upgrade() {
                preview.reorder(moved, target, is_after);
            }
        });
        Preview {
            dialog: dialog.downgrade(),
            parent: parent.upcast_ref::<gtk::Widget>().downgrade(),
            items: RefCell::default(),
            tray,
            others: [header.upcast(), caption_group.clone().upcast()],
            options,
            caption,
            caption_group,
        }
    });
    page.append(&preview.tray);

    let options = &preview.options;
    for action in [&options.compress, &options.group, &options.text_above] {
        let weak = Rc::downgrade(&preview);
        action.connect_state_notify(move |_| {
            if let Some(preview) = weak.upgrade() {
                preview.arrange();
            }
        });
    }
    // The menu takes the focus from the text.
    let typing = preview.caption.view.downgrade();
    options.button.connect_active_notify(move |button| {
        if let Some(caption) = typing.upgrade().filter(|_| !button.is_active()) {
            // The popover gives the focus to its button first.
            glib::idle_add_local_once(move || {
                caption.grab_focus();
            });
        }
    });
    let weak = Rc::downgrade(&preview);
    add.connect_clicked(move |button| {
        let weak = weak.clone();
        attach::pick_files(button, move |paths| {
            if let Some(preview) = weak.upgrade() {
                preview.add(paths);
            }
        });
    });
    dialog.add_controller(paste_shortcut(&preview));

    let (sending, picked) = (preview.clone(), effects.clone());
    let on_send = Rc::new(move |delivery| {
        let mut attachments = sending.attachments();
        attachments.effect_id = picked.take();
        on_send(attachments, delivery);
        sending.close();
    });
    send_menu::install(&send, effects, move || ways, {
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
            let is_video = is_video(&path);
            let picture = (is_video || is_photo(&path)).then(gtk::Picture::new);
            let edit_label = if is_video {
                gettext("Edit Video")
            } else {
                gettext("Edit Photo")
            };
            let edit = icon_button("ggram-settings-symbolic", &edit_label);
            let widget = match &picture {
                Some(picture) => image_tile(picture, &edit, &remove),
                None => file_row(&path, &remove),
            };
            if let Some(picture) = &picture {
                let weak = Rc::downgrade(self);
                picture.connect_paintable_notify(move |_| {
                    // The editor still holds the items while it sets the new picture.
                    let weak = weak.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(preview) = weak.upgrade() {
                            preview.arrange();
                        }
                    });
                });
            }
            if let Some(picture) = picture.as_ref().filter(|_| is_video) {
                self.load_video(picture, &widget, &path);
            }

            let (weak, target) = (Rc::downgrade(self), widget.downgrade());
            remove.connect_clicked(move |_| {
                if let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) {
                    preview.remove(&target);
                }
            });
            let (weak, target) = (Rc::downgrade(self), widget.downgrade());
            edit.connect_clicked(move |_| {
                if let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) {
                    preview.edit(&target);
                }
            });
            self.items.borrow_mut().push(Item {
                source: path.clone(),
                edit: None,
                cut: None,
                path,
                picture,
                decoded: None,
                is_video,
                widget,
            });
        }
        self.arrange();
        self.caption.view.grab_focus();
    }

    /// A video that can't be played here goes as a file.
    fn load_video(self: &Rc<Self>, picture: &gtk::Picture, tile: &gtk::Widget, path: &Path) {
        let (weak, picture, tile) = (Rc::downgrade(self), picture.clone(), tile.downgrade());
        let path = path.to_owned();
        glib::spawn_future_local(async move {
            let clip = gio::spawn_blocking(move || VideoClip::read(&path)).await;
            let (Some(preview), Some(tile)) = (weak.upgrade(), tile.upgrade()) else {
                return;
            };
            let Ok(Some(clip)) = clip else {
                return preview.show_as_file(&tile);
            };
            picture.set_paintable(Some(&clip.first.texture()));
            if let Some(tile) = tile.downcast_ref::<gtk::Overlay>() {
                let last = tile.last_child().filter(|it| it.has_css_class(CHIP_CLASS));
                if let Some(chip) = last {
                    tile.remove_overlay(&chip);
                }
                let items = preview.items.borrow();
                let item = items.iter().find(|item| item.widget == *tile);
                tile.add_overlay(&chip(clip.seconds, item.and_then(|item| item.cut)));
            }
        });
    }

    fn show_as_file(self: &Rc<Self>, tile: &gtk::Widget) {
        let path = {
            let items = self.items.borrow();
            let item = items.iter().find(|item| item.widget == *tile);
            item.map(|item| item.path.clone())
        };
        let Some(path) = path else { return };
        let remove = icon_button("ggram-close-symbolic", &gettext("Remove"));
        let row = file_row(&path, &remove);
        let (weak, target) = (Rc::downgrade(self), row.downgrade());
        remove.connect_clicked(move |_| {
            if let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) {
                preview.remove(&target);
            }
        });
        for item in self.items.borrow_mut().iter_mut() {
            if item.widget == *tile {
                (item.picture, item.is_video) = (None, false);
                item.widget = row.clone();
            }
        }
        self.arrange();
    }

    /// Editing again starts from the picked file, so nothing is lost.
    fn edit(self: &Rc<Self>, widget: &gtk::Widget) {
        let items = self.items.borrow();
        let Some(item) = items.iter().find(|item| item.widget == *widget) else {
            return;
        };
        if item.is_video {
            return self.cut(item, widget);
        }
        let (weak, target) = (Rc::downgrade(self), widget.downgrade());
        photo_editor::present(
            widget,
            item.source.clone(),
            item.edit.clone(),
            move |edited| {
                let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) else {
                    return;
                };
                let Some(edited) = edited else {
                    target.error_bell();
                    return;
                };
                let mut items = preview.items.borrow_mut();
                let item = items.iter_mut().find(|item| item.widget == target);
                if let Some(item) = item {
                    (item.path, item.edit) = (edited.path, edited.edit);
                    if let Some(picture) = &item.picture {
                        load_picture(picture, &item.path, item.decoded.unwrap_or(DECODE_SMALL));
                    }
                }
                drop(items);
                // Enter sends right after editing.
                preview.caption.view.grab_focus();
            },
        );
    }

    fn cut(self: &Rc<Self>, item: &Item, widget: &gtk::Widget) {
        let (weak, target) = (Rc::downgrade(self), widget.downgrade());
        cut::present(widget, item.source.clone(), item.cut, move |outcome| {
            let (Some(preview), Some(target)) = (weak.upgrade(), target.upgrade()) else {
                return;
            };
            let Some(outcome) = outcome else {
                target.error_bell();
                return;
            };
            let mut items = preview.items.borrow_mut();
            let item = items.iter_mut().find(|item| item.widget == target);
            if let Some(item) = item {
                (item.path, item.cut) = (outcome.path, outcome.cut);
                if let Some(picture) = &item.picture {
                    preview.load_video(picture, &target, &item.path);
                }
            }
            drop(items);
            preview.caption.view.grab_focus();
        });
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

    fn reorder(&self, moved: &gtk::Widget, target: &gtk::Widget, is_after: bool) {
        let mut items = self.items.borrow_mut();
        let find = |items: &[Item], widget: &gtk::Widget| {
            items.iter().position(|item| item.widget == *widget)
        };
        let Some(from) = find(&items, moved) else {
            return;
        };
        let item = items.remove(from);
        let to = find(&items, target).map_or(from, |target| target + usize::from(is_after));
        items.insert(to, item);
        drop(items);
        self.tray.glide();
        self.arrange();
    }

    fn close(&self) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.force_close();
        }
    }

    fn discard_question(&self) -> (String, String) {
        let items = self.items.borrow();
        let count = items.len();
        let is_image = |item: &Item| item.picture.is_some() && !item.is_video;
        let heading = if items.iter().all(is_image) {
            ngettext("Discard Image?", "Discard {count} Images?", count as u32)
        } else {
            ngettext("Discard File?", "Discard {count} Files?", count as u32)
        };
        let body = ngettext("It won't be sent.", "They won't be sent.", count as u32);
        (heading.replace("{count}", &count.to_string()), body)
    }

    /// Shows the text where it will stand.
    fn place_caption(&self) {
        let is_above = self.is_text_above();
        let content = self.caption_group.parent().and_downcast::<gtk::Box>();
        let Some((content, scroller)) = content.and_then(|content| {
            let caption: &gtk::Widget = self.caption_group.upcast_ref();
            let other = content.first_child().filter(|child| child != caption);
            Some((content.clone(), other.or_else(|| content.last_child())?))
        }) else {
            return;
        };
        let (top, bottom) = if is_above { (8, 0) } else { (0, 16) };
        self.caption_group.set_margin_top(top);
        self.caption_group.set_margin_bottom(bottom);
        content.reorder_child_after(&self.caption_group, (!is_above).then_some(&scroller));
        self.fit();
    }

    fn is_text_above(&self) -> bool {
        let options = &self.options;
        options.button.is_visible()
            && Options::is_on(&options.compress)
            && Options::is_on(&options.text_above)
    }

    /// Makes the dialog as large as the pictures need and the window allows.
    fn fit(&self) {
        let window = self.parent.upgrade().and_then(|parent| parent.root());
        let (Some(dialog), Some(window)) = (self.dialog.upgrade(), window) else {
            return;
        };
        let widest = (window.width() - 2 * AROUND).clamp(MIN_WIDTH, MAX_WIDTH);
        let inner = |width: i32| width - 2 * MARGIN;
        let others: i32 = self
            .others
            .iter()
            .filter(|widget| widget.is_visible())
            .map(|widget| widget.measure(gtk::Orientation::Vertical, inner(widest)).1)
            .sum();
        let margins = 4 * MARGIN;
        let most = (window.height() - 2 * AROUND - others - margins).max(MIN_PICTURE_HEIGHT);
        self.tray.set_most_height(most);
        let has_pictures = self
            .items
            .borrow()
            .iter()
            .any(|item| item.picture.is_some());
        let width = (MIN_WIDTH..=widest)
            .rev()
            .step_by(WIDTH_STEP)
            .find(|width| has_pictures && self.tray.height_at(inner(*width)) <= most)
            .unwrap_or(MIN_WIDTH);
        // An upright picture leaves room beside it.
        let used = self.tray.used_width(inner(width)) + 2 * MARGIN;
        dialog.set_content_width(used.max(MIN_WIDTH));
        refit(&dialog);
    }

    /// Puts the files in their order again and updates the title and options.
    fn arrange(&self) {
        let mut items = self.items.borrow_mut();
        let count = items.iter().filter(|item| item.picture.is_some()).count();
        let wanted = if count <= MAX_LARGE {
            DECODE_LARGE
        } else {
            DECODE_SMALL
        };
        for item in items.iter_mut().filter(|item| !item.is_video) {
            // What was decoded large stays so.
            if let Some(picture) = &item.picture
                && item.decoded.is_none_or(|size| size.0 < wanted.0)
            {
                item.decoded = Some(wanted);
                load_picture(picture, &item.path, wanted);
            }
        }
        drop(items);

        let items = self.items.borrow();
        let (images, files): (Vec<_>, Vec<_>) =
            items.iter().partition(|item| item.picture.is_some());
        let album = if Options::is_on(&self.options.group) {
            ALBUM_MAX
        } else {
            1
        };
        let entries = images.iter().chain(&files).map(|item| Entry {
            widget: item.widget.clone(),
            shape: item.picture.as_ref().map(shape_of),
        });
        self.tray.show(entries.collect(), album);

        let count = images.len() as u32;
        let videos = images.iter().filter(|item| item.is_video).count();
        self.options.name(count, videos as u32);
        // Files have neither.
        let is_media = Options::is_on(&self.options.compress);
        self.options.hide.set_enabled(is_media);
        self.options.text_above.set_enabled(is_media);
        if let Some(dialog) = self.dialog.upgrade() {
            let count = items.len();
            let title = if files.is_empty() && videos == 0 {
                ngettext("{count} Image", "{count} Images", count as u32)
            } else if videos == count {
                ngettext("{count} Video", "{count} Videos", count as u32)
            } else if files.is_empty() {
                gettext("{count} Photos and Videos")
            } else {
                ngettext("{count} File", "{count} Files", count as u32)
            };
            dialog.set_title(&title.replace("{count}", &count.to_string()));
        }
        drop((images, files));
        drop(items);
        self.place_caption();
    }

    fn attachments(&self) -> Attachments {
        let items = self.items.borrow();
        let (images, files): (Vec<_>, Vec<_>) =
            items.iter().partition(|item| item.picture.is_some());
        let medium = |item: &Item| Medium {
            path: item.path.clone(),
            is_gif: item.cut.is_some_and(|cut| cut.is_gif),
            stickers: item
                .edit
                .as_ref()
                .map(Edit::sticker_files)
                .unwrap_or_default(),
        };
        Attachments {
            media: images.into_iter().map(medium).collect(),
            files: files.into_iter().map(|item| item.path.clone()).collect(),
            caption: self.caption.text.get(),
            as_media: Options::is_on(&self.options.compress),
            is_grouped: Options::is_on(&self.options.group),
            is_hidden: Options::is_on(&self.options.hide),
            is_text_above: self.is_text_above(),
            effect_id: 0,
        }
    }
}

/// A square until the picture is there.
fn shape_of(picture: &gtk::Picture) -> (i32, i32) {
    let shape = picture
        .paintable()
        .map(|it| (it.intrinsic_width(), it.intrinsic_height()));
    shape
        .filter(|(width, height)| *width > 0 && *height > 0)
        .unwrap_or((1, 1))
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

    // Overlay children aren't measured: the tray sets the tile's size, not the picture.
    picture.set_content_fit(gtk::ContentFit::Cover);
    let tile = gtk::Overlay::builder()
        .child(&gtk::Box::default())
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["card"])
        .build();
    tile.add_overlay(picture);
    tile.add_overlay(&buttons);
    tile.upcast()
}

/// A video's length, and whether it is a GIF or silent.
fn chip(seconds: i32, cut: Option<Cut>) -> gtk::Box {
    let chip = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::End)
        .margin_start(8)
        .margin_bottom(8)
        .can_target(false)
        .css_classes(["osd", CHIP_CLASS, "numeric"])
        .build();
    let length = format_duration(seconds);
    let text = if cut.is_some_and(|cut| cut.is_gif) {
        format!("{} · {length}", gettext("GIF"))
    } else {
        length
    };
    if cut.is_some_and(|cut| cut.is_silent && !cut.is_gif) {
        chip.append(
            &gtk::Image::builder()
                .icon_name("ggram-volume-off-symbolic")
                .pixel_size(12)
                .build(),
        );
    }
    chip.append(&gtk::Label::new(Some(&text)));
    chip
}

fn load_picture(picture: &gtk::Picture, path: &Path, most: (i32, i32)) {
    let (widget, file) = (picture.clone(), path.to_string_lossy().into_owned());
    glib::spawn_future_local(async move {
        if let Some(texture) = media::decode_fit(file, most).await {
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
