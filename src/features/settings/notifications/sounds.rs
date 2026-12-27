//! Picks the sound of notifications: none, the app's own, or one saved in the account.

use std::cell::Cell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{InputFile, NotificationSounds};
use tdlib_rs::functions;
use tdlib_rs::types::{InputFileLocal, NotificationSound};

use super::RowGroup;
use crate::components::widgets::{confirm, icon_button};
use crate::features::chime;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::DEFAULT_SOUND;

const NO_SOUND: i64 = 0;

pub async fn saved() -> Result<Vec<NotificationSound>, TdError> {
    let NotificationSounds::NotificationSounds(found) =
        call(functions::get_saved_notification_sounds(client_id())).await?;
    Ok(found.notification_sounds)
}

pub fn name_of(id: i64, saved: &[NotificationSound]) -> String {
    match id {
        NO_SOUND => gettext("None"),
        DEFAULT_SOUND => gettext("Default"),
        _ => {
            let sound = saved.iter().find(|sound| sound.id == id);
            sound.map_or_else(|| gettext("Default"), title_of)
        }
    }
}

fn title_of(sound: &NotificationSound) -> String {
    if sound.title.is_empty() {
        gettext("Voice Message")
    } else {
        sound.title.clone()
    }
}

struct Picker {
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    tones: RowGroup,
    /// All rows show their check through this one.
    first: gtk::CheckButton,
    current: Cell<i64>,
    on_pick: Box<dyn Fn(i64)>,
}

pub fn present(parent: &impl IsA<gtk::Widget>, current: i64, on_pick: impl Fn(i64) + 'static) {
    let page = adw::PreferencesPage::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::builder().content(&toasts).build();
    view.add_top_bar(&adw::HeaderBar::new());
    let picker = Rc::new(Picker {
        dialog: adw::Dialog::builder()
            .title(gettext("Notification Sound"))
            .content_width(400)
            .content_height(560)
            .child(&view)
            .build(),
        toasts,
        tones: RowGroup::new(&gettext("Telegram Tones")),
        first: gtk::CheckButton::new(),
        current: Cell::new(current),
        on_pick: Box::new(on_pick),
    });

    let own = adw::PreferencesGroup::new();
    own.add(&picker.row(NO_SOUND, &gettext("None")));
    own.add(&picker.row(DEFAULT_SOUND, &gettext("Default")));
    page.add(&own);
    page.add(picker.tones.widget());
    let more = adw::PreferencesGroup::builder()
        .description(gettext("An MP3 file of up to 5 seconds and 300 KB"))
        .build();
    let upload = adw::ButtonRow::builder()
        .title(gettext("Upload Sound"))
        .start_icon_name("list-add-symbolic")
        .build();
    let this = Rc::downgrade(&picker);
    upload.connect_activated(move |_| {
        if let Some(picker) = this.upgrade() {
            picker.pick_file();
        }
    });
    more.add(&upload);
    page.add(&more);

    picker.load();
    picker.dialog.present(Some(parent));
    let kept = Cell::new(Some(picker.clone()));
    picker.dialog.connect_closed(move |_| drop(kept.take()));
}

impl Picker {
    fn row(self: &Rc<Self>, id: i64, title: &str) -> adw::ActionRow {
        let check = gtk::CheckButton::builder()
            .group(&self.first)
            .active(self.current.get() == id)
            .can_focus(false)
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .title(title)
            .use_markup(false)
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        let picker = Rc::downgrade(self);
        row.connect_activated(move |_| {
            if let Some(picker) = picker.upgrade() {
                picker.current.set(id);
                chime::play(id);
                (picker.on_pick)(id);
            }
        });
        row
    }

    fn load(self: &Rc<Self>) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            match saved().await {
                Ok(sounds) => picker.show(&sounds),
                Err(error) => picker.toast(&error.to_string()),
            }
        });
    }

    fn show(self: &Rc<Self>, sounds: &[NotificationSound]) {
        let rows = sounds.iter().map(|sound| {
            let row = self.row(sound.id, &title_of(sound));
            let delete = icon_button("ggram-delete-symbolic", &gettext("Delete"));
            delete.set_valign(gtk::Align::Center);
            let (picker, id) = (Rc::downgrade(self), sound.id);
            delete.connect_clicked(move |button| {
                let picker = picker.clone();
                confirm(
                    button,
                    &gettext("Delete Sound?"),
                    &gettext("It leaves this list on all your devices."),
                    &gettext("_Delete"),
                    move || {
                        if let Some(picker) = picker.upgrade() {
                            picker.delete(id);
                        }
                    },
                );
            });
            row.add_suffix(&delete);
            row.upcast()
        });
        self.tones.replace(rows.collect());
        self.tones.widget().set_visible(!sounds.is_empty());
    }

    fn delete(self: &Rc<Self>, id: i64) {
        let picker = self.clone();
        relm4::spawn_local(async move {
            let request = functions::remove_saved_notification_sound(id, client_id());
            match call(request).await {
                Ok(()) => picker.load(),
                Err(error) => picker.toast(&error.to_string()),
            }
        });
    }

    fn pick_file(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("Sounds")));
        for mime in ["audio/mpeg", "audio/ogg"] {
            filter.add_mime_type(mime);
        }
        let files = gtk::FileDialog::builder()
            .title(gettext("Upload Sound"))
            .default_filter(&filter)
            .modal(true)
            .build();
        let window = self.dialog.root().and_downcast::<gtk::Window>();
        let picker = self.clone();
        files.open(
            window.as_ref(),
            gtk::gio::Cancellable::NONE,
            move |result| {
                if let Some(path) = result.ok().and_then(|file| file.path()) {
                    picker.upload(path.to_string_lossy().into_owned());
                }
            },
        );
    }

    fn upload(self: Rc<Self>, path: String) {
        relm4::spawn_local(async move {
            let file = InputFile::Local(InputFileLocal { path });
            match call(functions::add_saved_notification_sound(file, client_id())).await {
                Ok(_) => self.load(),
                Err(error) => self.toast(&error.to_string()),
            }
        });
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }
}
