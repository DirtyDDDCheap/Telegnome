//! What one chat does otherwise than the others of its kind.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::functions;
use tdlib_rs::types::{Chat, ChatNotificationSettings};

use super::sounds;
use crate::libs::tdlib::{MUTE_FOREVER_S, call, client_id};
use crate::modules::store::{DEFAULT_SOUND, SharedStore, Store};

/// Such as "Off, Sound: None".
pub fn summary(chat: &Chat, store: &Store) -> String {
    let own = &chat.notification_settings;
    let mut parts = vec![if store.is_muted(chat) {
        gettext("Off")
    } else {
        gettext("On")
    }];
    if !own.use_default_sound {
        parts.push(if own.sound_id == 0 {
            gettext("without sound")
        } else {
            gettext("own sound")
        });
    }
    if !own.use_default_show_preview {
        parts.push(if own.show_preview {
            gettext("with preview")
        } else {
            gettext("without preview")
        });
    }
    parts.join(", ")
}

struct Editor {
    chat_id: i64,
    settings: RefCell<ChatNotificationSettings>,
    toasts: adw::ToastOverlay,
    sound: adw::ActionRow,
}

/// `on_closed` runs after the last change.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    chat_id: i64,
    on_closed: impl Fn() + 'static,
) {
    let (title, settings, is_muted) = {
        let store = store.borrow();
        let Some(chat) = store.chats.get(&chat_id) else {
            return;
        };
        (
            store.display_title(chat),
            chat.notification_settings.clone(),
            store.is_muted(chat),
        )
    };
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::builder().content(&toasts).build();
    let header = adw::HeaderBar::builder()
        .title_widget(&adw::WindowTitle::new(&gettext("Notifications"), &title))
        .build();
    view.add_top_bar(&header);
    let dialog = adw::Dialog::builder()
        .title(gettext("Notifications"))
        .content_width(480)
        .child(&view)
        .build();

    let shows = choice_row(
        &gettext("Notifications"),
        (!settings.use_default_mute_for).then_some(!is_muted),
    );
    let preview = choice_row(
        &gettext("Message Preview"),
        (!settings.use_default_show_preview).then_some(settings.show_preview),
    );
    let sound = adw::ActionRow::builder()
        .title(gettext("Sound"))
        .activatable(true)
        .build();
    sound.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
    let group = adw::PreferencesGroup::new();
    group.add(&shows);
    group.add(&sound);
    group.add(&preview);
    page.append(&group);

    let editor = Rc::new(Editor {
        chat_id,
        settings: RefCell::new(settings),
        toasts,
        sound,
    });
    editor.show_sound();
    let this = editor.clone();
    shows.connect_selected_notify(move |row| {
        let choice = chosen(row);
        this.change(|settings| {
            settings.use_default_mute_for = choice.is_none();
            settings.mute_for = if choice == Some(false) {
                MUTE_FOREVER_S
            } else {
                0
            };
        });
    });
    let this = editor.clone();
    preview.connect_selected_notify(move |row| {
        let choice = chosen(row);
        this.change(|settings| {
            settings.use_default_show_preview = choice.is_none();
            settings.show_preview = choice.unwrap_or_default();
        });
    });
    let this = Rc::downgrade(&editor);
    editor.sound.connect_activated(move |row| {
        let Some(editor) = this.upgrade() else { return };
        let current = {
            let settings = editor.settings.borrow();
            if settings.use_default_sound {
                DEFAULT_SOUND
            } else {
                settings.sound_id
            }
        };
        sounds::present(row, current, move |id| {
            editor.change(|settings| {
                settings.use_default_sound = id == DEFAULT_SOUND;
                settings.sound_id = id;
            });
            editor.show_sound();
        });
    });

    let reset = adw::ButtonRow::builder()
        .title(gettext("Use the Default Settings"))
        .css_classes(["button", "destructive-action"])
        .build();
    let (this, closing) = (editor, dialog.downgrade());
    reset.connect_activated(move |_| {
        this.change(|settings| {
            settings.use_default_mute_for = true;
            settings.use_default_sound = true;
            settings.use_default_show_preview = true;
        });
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
    });
    let end = adw::PreferencesGroup::new();
    end.add(&reset);
    page.append(&end);
    dialog.connect_closed(move |_| on_closed());
    dialog.present(Some(parent));
}

impl Editor {
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut ChatNotificationSettings)) {
        change(&mut self.settings.borrow_mut());
        let (editor, settings) = (self.clone(), self.settings.borrow().clone());
        relm4::spawn_local(async move {
            let request =
                functions::set_chat_notification_settings(editor.chat_id, settings, client_id());
            if let Err(error) = call(request).await {
                editor.toasts.add_toast(adw::Toast::new(&error.to_string()));
            }
        });
    }

    fn show_sound(self: &Rc<Self>) {
        let editor = self.clone();
        relm4::spawn_local(async move {
            let (is_default, id) = {
                let settings = editor.settings.borrow();
                (settings.use_default_sound, settings.sound_id)
            };
            let name = if is_default {
                gettext("Default")
            } else {
                sounds::name_of(id, &sounds::saved().await.unwrap_or_default())
            };
            editor.sound.set_subtitle(&name);
        });
    }
}

/// `None` is what the other chats of this kind do.
fn choice_row(title: &str, choice: Option<bool>) -> adw::ComboRow {
    let labels = [gettext("Default"), gettext("On"), gettext("Off")];
    adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(
            &labels.each_ref().map(String::as_str),
        ))
        .selected(match choice {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        })
        .build()
}

fn chosen(row: &adw::ComboRow) -> Option<bool> {
    match row.selected() {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}
