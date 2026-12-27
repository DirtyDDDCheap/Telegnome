//! Makes a channel: its name and description, then who can find it, then the first subscribers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{Chat as CreatedChat, ChatInviteLink, ChatType, SupergroupFullInfo};
use tdlib_rs::functions;

use crate::components::text_area_row::TextAreaRow;
use crate::components::username_field::UsernameField;
use crate::components::widgets::{ask_before_discarding, hint};
use crate::features::members;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

const TITLE_MAX: i32 = 128;
const DESCRIPTION_MAX: i32 = 255;
/// The channel's own auto-delete timer; 0 turns it off.
const NO_AUTO_DELETE: i32 = 0;

pub enum Event {
    /// The channel exists; its chat should open.
    Created(i64),
    Toast(String),
}

#[derive(Clone, Copy)]
struct Channel {
    chat_id: i64,
    supergroup_id: i64,
}

struct Dialog {
    dialog: glib::WeakRef<adw::Dialog>,
    navigation: adw::NavigationView,
    toasts: adw::ToastOverlay,
    name: adw::EntryRow,
    description: TextAreaRow,
    channel: Cell<Option<Channel>>,
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    on_event: impl Fn(Event) + 'static,
) {
    let dialog = adw::Dialog::builder()
        .title(gettext("New Channel"))
        .content_width(400)
        .content_height(480)
        .build();
    let this = Rc::new(Dialog {
        dialog: dialog.downgrade(),
        navigation: adw::NavigationView::new(),
        toasts: adw::ToastOverlay::new(),
        name: adw::EntryRow::builder()
            .title(gettext("Channel Name"))
            .max_length(TITLE_MAX)
            .build(),
        description: TextAreaRow::new(&gettext("Description"), DESCRIPTION_MAX),
        channel: Cell::default(),
    });
    this.navigation.add(&this.name_page());
    this.toasts.set_child(Some(&this.navigation));
    dialog.set_child(Some(&this.toasts));

    let weak = Rc::downgrade(&this);
    ask_before_discarding(&dialog, move || {
        weak.upgrade().is_some_and(|this| {
            let is_empty = this.name.text().is_empty() && this.description.text().is_empty();
            this.channel.get().is_none() && !is_empty
        })
    });

    // Once the channel exists, closing the dialog in any way goes on to it.
    let (window, store) = (parent.clone(), store.clone());
    let kept = RefCell::new(Some(this.clone()));
    let on_event = Rc::new(on_event);
    dialog.connect_closed(move |_| {
        let Some(channel) = kept.take().and_then(|this| this.channel.get()) else {
            return;
        };
        on_event(Event::Created(channel.chat_id));
        let on_event = on_event.clone();
        members::add_first(&window, &store, channel.chat_id, move |error| {
            on_event(Event::Toast(error));
        });
    });
    dialog.present(Some(parent));
    this.name.grab_focus();
}

impl Dialog {
    fn name_page(self: &Rc<Self>) -> adw::NavigationPage {
        let texts = adw::PreferencesGroup::builder()
            .description(gettext(
                "Channels are a one-to-many tool for broadcasting your messages to unlimited audiences.",
            ))
            .build();
        texts.add(&self.name);
        texts.add(&self.description.row);
        texts.add(&hint(&gettext(
            "You can provide an optional description for your channel.",
        )));

        let next = main_button(&gettext("Next"));
        next.set_sensitive(false);
        let button = next.clone();
        self.name.connect_changed(move |name| {
            button.set_sensitive(!name.text().trim().is_empty());
        });
        let button = next.clone();
        self.name.connect_entry_activated(move |_| {
            button.activate();
        });
        let this = Rc::downgrade(self);
        next.connect_clicked(move |button| {
            if let Some(this) = this.upgrade() {
                button.set_sensitive(false);
                let button = button.clone();
                relm4::spawn_local(async move {
                    match this.create().await {
                        Ok(channel) => {
                            this.channel.set(Some(channel));
                            this.navigation.push(&this.type_page(channel));
                        }
                        Err(error) => {
                            button.set_sensitive(true);
                            this.toast(&error.to_string());
                        }
                    }
                });
            }
        });
        page(&gettext("New Channel"), &next, &[&texts])
    }

    async fn create(&self) -> Result<Channel, TdError> {
        let request = functions::create_new_supergroup_chat(
            self.name.text().trim().to_owned(),
            false,
            true,
            self.description.text(),
            None,
            NO_AUTO_DELETE,
            false,
            client_id(),
        );
        let CreatedChat::Chat(chat) = call(request).await?;
        Ok(Channel {
            chat_id: chat.id,
            supergroup_id: match chat.r#type {
                ChatType::Supergroup(t) => t.supergroup_id,
                _ => 0,
            },
        })
    }

    fn type_page(self: &Rc<Self>, channel: Channel) -> adw::NavigationPage {
        let private = type_row(
            &gettext("Private"),
            &gettext("Private channels can only be joined via invite link."),
        );
        let public = type_row(
            &gettext("Public"),
            &gettext("Public channels can be found in search, anyone can join them."),
        );
        public.1.set_group(Some(&private.1));
        private.1.set_active(true);
        let kinds = adw::PreferencesGroup::builder()
            .title(gettext("Channel Type"))
            .build();
        kinds.add(&public.0);
        kinds.add(&private.0);

        let link = self.link_group(channel);
        let username = UsernameField::new(channel.chat_id, "");
        let name = adw::PreferencesGroup::new();
        name.add(&username.row);
        name.add(&username.status);
        name.add(&hint(&gettext(
            "If you set a username, other people will be able to find and join your channel. Use at least 5 letters a–z, digits and underscores.",
        )));
        name.set_visible(false);

        let next = main_button(&gettext("Next"));
        // Weak: the field and the check button both call it.
        let refresh = {
            let (field, is_public) = (Rc::downgrade(&username), public.1.downgrade());
            let next = next.downgrade();
            move || {
                if let (Some(field), Some(is_public), Some(next)) =
                    (field.upgrade(), is_public.upgrade(), next.upgrade())
                {
                    let is_named = field.is_ok() && !field.text().is_empty();
                    next.set_sensitive(!is_public.is_active() || is_named);
                }
            }
        };
        username.connect_changed(refresh.clone());
        let (links, names, entry) = (link.clone(), name.clone(), username.row.clone());
        public.1.connect_toggled(move |public| {
            links.set_visible(!public.is_active());
            names.set_visible(public.is_active());
            if public.is_active() {
                entry.grab_focus();
            }
            refresh();
        });

        let this = Rc::downgrade(self);
        let is_public = public.1.clone();
        next.connect_clicked(move |button| {
            let Some(this) = this.upgrade() else {
                return;
            };
            if !is_public.is_active() {
                this.close();
                return;
            }
            button.set_sensitive(false);
            let (button, name) = (button.clone(), username.text());
            relm4::spawn_local(async move {
                let set =
                    functions::set_supergroup_username(channel.supergroup_id, name, client_id());
                match call(set).await {
                    Ok(()) => this.close(),
                    Err(error) => {
                        button.set_sensitive(true);
                        this.toast(&error.to_string());
                    }
                }
            });
        });
        let page = page(&gettext("Channel Type"), &next, &[&kinds, &link, &name]);
        // The channel is there already, going back would make a second one.
        page.set_can_pop(false);
        page
    }

    fn link_group(self: &Rc<Self>, channel: Channel) -> adw::PreferencesGroup {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(gettext("Invite Link"))
            .title_lines(1)
            .css_classes(["property"])
            .activatable(true)
            .sensitive(false)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("ggram-copy-symbolic"));
        let this = Rc::downgrade(self);
        row.connect_activated(move |row| {
            if let (Some(this), Some(link)) = (this.upgrade(), row.subtitle()) {
                row.clipboard().set_text(&link);
                this.toast(&gettext("Link copied"));
            }
        });

        let (this, shown) = (self.clone(), row.clone());
        relm4::spawn_local(async move {
            match invite_link(channel).await {
                Ok(link) => {
                    shown.set_subtitle(&link);
                    shown.set_sensitive(true);
                }
                Err(error) => this.toast(&error.to_string()),
            }
        });

        let group = adw::PreferencesGroup::new();
        group.add(&row);
        group.add(&hint(&gettext(
            "People can join your channel by following this link. You can revoke the link at any time.",
        )));
        group
    }

    fn close(&self) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.force_close();
        }
    }

    fn toast(&self, text: &str) {
        let toast = adw::Toast::builder().title(text).use_markup(false).build();
        self.toasts.add_toast(toast);
    }
}

/// Telegram usually makes a link along with the channel; asking for a new one would revoke it.
async fn invite_link(channel: Channel) -> Result<String, TdError> {
    let request = functions::get_supergroup_full_info(channel.supergroup_id, client_id());
    let SupergroupFullInfo::SupergroupFullInfo(info) = call(request).await?;
    if let Some(link) = info.invite_link {
        return Ok(link.invite_link);
    }
    let request = functions::replace_primary_chat_invite_link(channel.chat_id, client_id());
    let ChatInviteLink::ChatInviteLink(link) = call(request).await?;
    Ok(link.invite_link)
}

fn page(
    title: &str,
    button: &gtk::Button,
    groups: &[&adw::PreferencesGroup],
) -> adw::NavigationPage {
    let content = adw::PreferencesPage::new();
    for group in groups {
        content.add(*group);
    }
    let header = adw::HeaderBar::new();
    header.pack_end(button);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    adw::NavigationPage::new(&view, title)
}

fn main_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["suggested-action"])
        .build()
}

fn type_row(title: &str, subtitle: &str) -> (adw::ActionRow, gtk::CheckButton) {
    let check = gtk::CheckButton::builder()
        .valign(gtk::Align::Center)
        .build();
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable_widget(&check)
        .build();
    row.add_prefix(&check);
    (row, check)
}
