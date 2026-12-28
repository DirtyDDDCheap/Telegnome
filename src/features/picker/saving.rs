//! "Save As" for a sticker or custom emoji, and the download of a whole set.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};
use tdlib_rs::types::{File, Sticker, StickerSet};

use super::menu::Menu;
use crate::features::media::downloads::{download, download_now, latest};
use crate::features::media::{self, Media};
use crate::libs::animation::Format;
use crate::libs::sticker_export::{self, Source, Target};

/// Telegram draws its stickers on a square of this side.
const SIDE: i32 = 512;
/// Folders of the same name that are looked past for a free one.
const FOLDERS: usize = 1000;

pub type Notify = Rc<dyn Fn(String)>;

/// A sticker's file, and what it takes to turn it into another one.
#[derive(Clone)]
pub struct Drawing {
    file: File,
    format: Option<Format>,
    size: (i32, i32),
}

impl Drawing {
    pub fn of_sticker(sticker: &Sticker) -> Self {
        Self::of_media(&media::sticker_media(sticker, SIDE))
    }

    pub fn of_media(media: &Media) -> Self {
        let (width, height) = media.natural;
        let size = match media.motion {
            Some(Format::Lottie) => (SIDE, SIDE),
            // A message shows them smaller than they are.
            _ => {
                let scale = f64::from(SIDE) / f64::from(width.max(height).max(1));
                let side = |side: i32| ((f64::from(side) * scale).round() as i32).clamp(1, SIDE);
                (side(width), side(height))
            }
        };
        Self {
            file: media.file.clone(),
            format: media.motion,
            size,
        }
    }

    /// The most useful one goes first.
    fn targets(&self) -> &'static [Target] {
        match self.format {
            None => &[Target::Png, Target::Original],
            Some(Format::Lottie) => &[Target::Svg, Target::Png, Target::Moving, Target::Original],
            Some(_) => &[Target::Png, Target::Moving, Target::Original],
        }
    }

    fn extension(&self, target: Target) -> &'static str {
        match (target, self.format) {
            (Target::Png, _) => "png",
            (Target::Svg, _) => "svg",
            (Target::Moving, _) | (Target::Original, None) => "webp",
            (Target::Original, Some(Format::Lottie)) => "tgs",
            (Target::Original, Some(Format::Webm)) => "webm",
            (Target::Original, Some(Format::Mp4)) => "mp4",
        }
    }

    fn label(&self, target: Target) -> String {
        match (target, self.format) {
            (Target::Png, _) => "PNG".to_owned(),
            (Target::Svg, _) => "SVG".to_owned(),
            (Target::Moving, _) => gettext("Animated WebP"),
            (Target::Original, None) => "WebP".to_owned(),
            (Target::Original, Some(_)) => {
                let format = self.extension(target).to_uppercase();
                gettext("{format} (Original)").replace("{format}", &format)
            }
        }
    }

    async fn save(self, target: Target, to: PathBuf) -> bool {
        let known = latest(&self.file).local;
        let path = if known.is_downloading_completed {
            Some(known.path)
        } else {
            download_now(self.file.id).await
        };
        let Some(path) = path else {
            return false;
        };
        let source = Source {
            path,
            format: self.format,
            size: self.size,
        };
        sticker_export::save(source, target, to).await
    }
}

fn action_of(target: Target) -> &'static str {
    match target {
        Target::Original => "original",
        Target::Png => "png",
        Target::Moving => "moving",
        Target::Svg => "svg",
    }
}

/// Asks for the format in a menu over `widget`, and then for a place.
pub fn show(widget: &gtk::Widget, drawing: &Drawing, notify: &Notify) {
    let menu = Menu::new();
    for target in drawing.targets() {
        let (widget, drawing, notify) = (widget.downgrade(), drawing.clone(), notify.clone());
        menu.add(action_of(*target), drawing.label(*target), move || {
            if let Some(widget) = widget.upgrade() {
                save_one(&widget, drawing.clone(), *target, notify.clone());
            }
        });
    }
    menu.open(widget);
}

fn save_one(widget: &gtk::Widget, drawing: Drawing, target: Target, notify: Notify) {
    let stamp = glib::DateTime::now_local()
        .and_then(|now| now.format("%Y-%m-%d_%H-%M-%S"))
        .unwrap_or_default();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Save As"))
        .initial_name(format!("sticker_{stamp}.{}", drawing.extension(target)))
        .build();
    let window = widget.root().and_downcast::<gtk::Window>();
    glib::spawn_future_local(async move {
        let Ok(to) = dialog.save_future(window.as_ref()).await else {
            return;
        };
        let Some(to) = to.path() else {
            return notify(gettext("Files can only be saved on this computer"));
        };
        let is_saved = drawing.save(target, to.clone()).await;
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        notify(if is_saved {
            gettext("Saved “{name}”").replace("{name}", &name)
        } else {
            gettext("Could not save “{name}”").replace("{name}", &name)
        });
    });
}

/// Saves all of `set` into a new folder. The button counts what is done.
pub fn set_button(set: &StickerSet, notify: Notify) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(gettext("Download All"))
        .css_classes(["pill"])
        .visible(!set.stickers.is_empty())
        .build();
    let drawings: Rc<Vec<Drawing>> =
        Rc::new(set.stickers.iter().map(Drawing::of_sticker).collect());
    let title = set.title.clone();
    button.connect_clicked(move |button| {
        let menu = Menu::new();
        for target in [Target::Svg, Target::Png, Target::Moving, Target::Original] {
            if !drawings.iter().any(|it| it.targets().contains(&target)) {
                continue;
            }
            let label = match target {
                Target::Original => gettext("Original Files"),
                Target::Png => "PNG".to_owned(),
                Target::Svg => "SVG".to_owned(),
                Target::Moving => gettext("Animated WebP"),
            };
            let (button, drawings) = (button.downgrade(), drawings.clone());
            let (title, notify) = (title.clone(), notify.clone());
            menu.add(action_of(target), label, move || {
                if let Some(button) = button.upgrade() {
                    let (drawings, title) = (drawings.clone(), title.clone());
                    glib::spawn_future_local(save_all(
                        button,
                        drawings,
                        title,
                        target,
                        notify.clone(),
                    ));
                }
            });
        }
        menu.open(button.upcast_ref());
    });
    button
}

async fn save_all(
    button: gtk::Button,
    drawings: Rc<Vec<Drawing>>,
    title: String,
    target: Target,
    notify: Notify,
) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Choose a Folder"))
        .build();
    let window = button.root().and_downcast::<gtk::Window>();
    let Ok(folder) = dialog.select_folder_future(window.as_ref()).await else {
        return;
    };
    let Some(folder) = folder.path() else {
        return notify(gettext("Files can only be saved on this computer"));
    };
    let name = folder_name(&title);
    let made = gio::spawn_blocking(move || new_folder(&folder, &name)).await;
    let Some(folder) = made.ok().flatten() else {
        return notify(gettext("Could not make a folder there"));
    };

    button.set_sensitive(false);
    for drawing in drawings.iter() {
        download(&latest(&drawing.file));
    }
    let all = drawings.len();
    let digits = all.to_string().len();
    let mut saved = 0;
    for (index, drawing) in drawings.iter().enumerate() {
        button.set_label(&format!("{} / {all}", index + 1));
        // What has no such format stays as it is.
        let target = if drawing.targets().contains(&target) {
            target
        } else {
            Target::Original
        };
        let number = index + 1;
        let to = folder.join(format!("{number:0digits$}.{}", drawing.extension(target)));
        saved += usize::from(drawing.clone().save(target, to).await);
    }
    button.set_label(&gettext("Download All"));
    button.set_sensitive(true);

    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let text = if saved == all {
        ngettext(
            "Saved {count} file to “{name}”",
            "Saved {count} files to “{name}”",
            saved as u32,
        )
    } else {
        gettext("Only {count} of {all} could be saved to “{name}”")
    };
    notify(
        text.replace("{count}", &saved.to_string())
            .replace("{all}", &all.to_string())
            .replace("{name}", &name),
    );
}

/// The title of a set without what a folder can't be called.
fn folder_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if c == '/' || c.is_control() { '-' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() {
        "stickers".to_owned()
    } else {
        // File systems take 255 bytes; there are at most 64 characters of up to four.
        name.chars().take(60).collect()
    }
}

/// Never writes into a folder that is there already.
fn new_folder(parent: &Path, name: &str) -> Option<PathBuf> {
    (1..FOLDERS).find_map(|number| {
        let folder = parent.join(if number == 1 {
            name.to_owned()
        } else {
            format!("{name} {number}")
        });
        std::fs::create_dir(&folder).ok().map(|()| folder)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_folder() {
        assert_eq!(folder_name("Cats / Dogs"), "Cats - Dogs");
        assert_eq!(folder_name(" ../.."), "-..");
        assert_eq!(folder_name("..."), "stickers");
    }

    #[test]
    fn a_folder_in_use_is_left_alone() {
        let parent = std::env::temp_dir().join(format!("ggram-sets-{}", std::process::id()));
        std::fs::create_dir_all(&parent).unwrap();
        assert_eq!(new_folder(&parent, "Cats"), Some(parent.join("Cats")));
        assert_eq!(new_folder(&parent, "Cats"), Some(parent.join("Cats 2")));
        std::fs::remove_dir_all(&parent).unwrap();
        assert_eq!(new_folder(&parent, "Cats"), None);
    }
}
