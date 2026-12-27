//! The card above a chat with someone new: adding them, blocking them, reporting spam.

mod add_contact;

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::{BlockList, ChatActionBar};
use tdlib_rs::functions;
use tdlib_rs::types::Chat;

use crate::components::widgets::{confirm, icon_button};
use crate::features::members::sender_of;
use crate::features::report;
use crate::libs::tdlib::{TdError, call, client_id, fire};
use crate::modules::chats;
use crate::modules::store::{self, SharedStore, Store, user_name};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Offer {
    AddContact,
    SharePhone,
    Block,
    ReportSpam,
    Unarchive,
}

impl Offer {
    /// What Telegram suggests to do with the chat, from left to right.
    fn all_of(bar: &ChatActionBar) -> Vec<Self> {
        let (offers, can_unarchive) = match bar {
            ChatActionBar::ReportAddBlock(bar) => {
                (vec![Self::Block, Self::AddContact], bar.can_unarchive)
            }
            ChatActionBar::ReportSpam(bar) => (vec![Self::ReportSpam], bar.can_unarchive),
            ChatActionBar::BotInvite(bar) => (vec![Self::ReportSpam], bar.can_unarchive),
            ChatActionBar::AddContact => (vec![Self::AddContact], false),
            ChatActionBar::SharePhoneNumber => (vec![Self::SharePhone], false),
            ChatActionBar::InviteMembers | ChatActionBar::JoinRequest(_) => (Vec::new(), false),
        };
        let unarchive = can_unarchive.then_some(Self::Unarchive);
        offers.into_iter().chain(unarchive).collect()
    }

    fn label(self) -> String {
        match self {
            Self::AddContact => gettext("Add Contact"),
            Self::SharePhone => gettext("Share My Phone Number"),
            Self::Block => gettext("Block User"),
            Self::ReportSpam => gettext("Report Spam"),
            Self::Unarchive => gettext("Unarchive"),
        }
    }

    fn is_destructive(self) -> bool {
        matches!(self, Self::Block | Self::ReportSpam)
    }
}

pub struct StrangerBar {
    pub root: gtk::Box,
    row: gtk::Box,
    store: SharedStore,
    /// The chat and what the card has for it now.
    shown: RefCell<Option<(i64, ChatActionBar)>>,
    on_notice: Rc<dyn Fn(String)>,
}

impl StrangerBar {
    /// `on_notice` gets what to tell the user.
    pub fn new(store: SharedStore, on_notice: impl Fn(String) + 'static) -> Self {
        let row = gtk::Box::builder()
            .css_classes(["player-bar", "player-row", "request-bar"])
            .hexpand(true)
            .build();
        let root = gtk::Box::builder()
            .css_classes(["player-slot"])
            .visible(false)
            .build();
        root.append(&row);
        Self {
            root,
            row,
            store,
            shown: RefCell::default(),
            on_notice: Rc::new(on_notice),
        }
    }

    /// `None` for a page without such a card.
    pub fn show(&self, chat_id: Option<i64>) {
        let bar = {
            let store = self.store.borrow();
            let chat = chat_id.and_then(|id| store.chats.get(&id));
            chat.and_then(|chat| Some((chat.id, chat.action_bar.clone()?)))
        };
        if *self.shown.borrow() == bar {
            return;
        }
        self.shown.replace(bar.clone());
        while let Some(child) = self.row.first_child() {
            self.row.remove(&child);
        }
        if let Some((chat_id, bar)) = &bar {
            self.fill(*chat_id, bar);
        }
        self.root.set_visible(self.row.first_child().is_some());
    }

    fn fill(&self, chat_id: i64, bar: &ChatActionBar) {
        let offers = Offer::all_of(bar);
        if let ChatActionBar::JoinRequest(request) = bar {
            let text = if request.is_channel {
                gettext("An admin of “{title}”, a channel you asked to join")
            } else {
                gettext("An admin of “{title}”, a group you asked to join")
            };
            let label = gtk::Label::builder()
                .label(text.replace("{title}", &request.title))
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .hexpand(true)
                .build();
            self.row.append(&label);
        } else if offers.is_empty() {
            return;
        }

        let buttons = gtk::Box::builder()
            .homogeneous(true)
            .spacing(4)
            .hexpand(!offers.is_empty())
            .build();
        for offer in offers {
            let label = gtk::Label::builder()
                .label(offer.label())
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let button = gtk::Button::builder()
                .child(&label)
                .hexpand(true)
                .css_classes(["flat", "stranger-offer"])
                .build();
            if offer.is_destructive() {
                button.add_css_class("destructive");
            }
            let (store, notice) = (self.store.clone(), self.on_notice.clone());
            button.connect_clicked(move |button| {
                run(offer, chat_id, &store, button.upcast_ref(), &notice);
            });
            buttons.append(&button);
        }
        self.row.append(&buttons);
        let hide = icon_button("ggram-close-symbolic", &gettext("Hide"));
        hide.set_valign(gtk::Align::Fill);
        // Telegram takes the card away on all devices, and tells so.
        hide.connect_clicked(move |_| {
            fire(functions::remove_chat_action_bar(chat_id, client_id()));
        });
        self.row.append(&hide);
    }
}

fn run(
    offer: Offer,
    chat_id: i64,
    store: &SharedStore,
    parent: &gtk::Widget,
    on_notice: &Rc<dyn Fn(String)>,
) {
    let name = name_of(&store.borrow(), chat_id);
    let notice = on_notice.clone();
    // The button goes away together with the card.
    let Some(window) = parent.root() else {
        return;
    };
    match offer {
        Offer::AddContact => {
            let user = store.borrow().users.get(&chat_id).cloned();
            if let Some(user) = user {
                add_contact::present(&window, &user, move |text| notice(text));
            }
        }
        Offer::SharePhone => ask(
            &window,
            &gettext("Share My Phone Number"),
            &gettext("You can make your phone visible to {name}.").replace("{name}", &name),
            &gettext("Share"),
            move || {
                let request = call(functions::share_phone_number(chat_id, client_id()));
                spawn(request, &notice);
            },
        ),
        Offer::Block => ask_block(&window, chat_id, &name, notice),
        Offer::ReportSpam => ask_report(&window, store, chat_id, notice),
        Offer::Unarchive => spawn(chats::set_archived(chat_id, false), &notice),
    }
}

fn name_of(store: &Store, chat_id: i64) -> String {
    match store.users.get(&chat_id) {
        Some(user) => user_name(user),
        None => (store.chats.get(&chat_id)).map_or_else(String::new, |chat| chat.title.clone()),
    }
}

/// A question about something that is no loss.
fn ask(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    accept: &str,
    on_accept: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("accept", accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("accept"), move |_, _| on_accept());
    dialog.present(Some(parent));
}

fn ask_block(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    name: &str,
    on_notice: Rc<dyn Fn(String)>,
) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Block User")),
        Some(
            &gettext("Do you want to block {name} from messaging and calling you on Telegram?")
                .replace("{name}", name),
        ),
    );
    let spam = gtk::CheckButton::with_label(&gettext("Report Spam"));
    dialog.set_extra_child(Some(&spam));
    let (cancel, block) = (gettext("_Cancel"), gettext("Block"));
    dialog.add_responses(&[("cancel", &cancel), ("accept", &block)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let window = parent.upcast_ref::<gtk::Widget>().downgrade();
    dialog.connect_response(Some("accept"), move |_, _| {
        let list = Some(BlockList::Main);
        let request =
            functions::set_message_sender_block_list(sender_of(chat_id), list, client_id());
        spawn(call(request), &on_notice);
        if let Some(window) = window.upgrade().filter(|_| spam.is_active()) {
            let notice = on_notice.clone();
            report::present(&window, chat_id, Vec::new(), move |_, text| notice(text));
        }
    });
    dialog.present(Some(parent));
}

/// Nobody stays in a group that sends spam.
fn ask_report(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    chat_id: i64,
    on_notice: Rc<dyn Fn(String)>,
) {
    let store = store.borrow();
    let chat: Option<&Chat> = store.chats.get(&chat_id);
    let is_private = chat.is_some_and(store::is_private);
    let question = if is_private {
        gettext("Are you sure you want to report spam from this user?")
    } else if chat.is_some_and(crate::modules::permissions::is_channel) {
        gettext("Report Spam and Leave Channel?")
    } else {
        gettext("Report Spam and Leave Group?")
    };
    drop(store);
    let window = parent.upcast_ref::<gtk::Widget>().downgrade();
    let heading = gettext("Report Spam");
    confirm(parent, &heading, &question, &heading, move || {
        let Some(window) = window.upgrade() else {
            return;
        };
        let notice = on_notice.clone();
        report::present(&window, chat_id, Vec::new(), move |is_sent, text| {
            notice(text);
            if is_sent && !is_private {
                spawn(call(functions::leave_chat(chat_id, client_id())), &notice);
            }
        });
    });
}

fn spawn(
    request: impl Future<Output = Result<(), TdError>> + 'static,
    on_error: &Rc<dyn Fn(String)>,
) {
    let on_error = on_error.clone();
    glib::spawn_future_local(async move {
        if let Err(error) = request.await {
            on_error(error.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tdlib_rs::types::ChatActionBarReportAddBlock;

    #[test]
    fn an_archived_stranger_can_come_back_to_the_list() {
        let bar = |can_unarchive| {
            ChatActionBar::ReportAddBlock(ChatActionBarReportAddBlock {
                can_unarchive,
                ..Default::default()
            })
        };
        assert_eq!(
            Offer::all_of(&bar(false)),
            [Offer::Block, Offer::AddContact]
        );
        assert_eq!(Offer::all_of(&bar(true)).last(), Some(&Offer::Unarchive));
        assert!(Offer::all_of(&ChatActionBar::InviteMembers).is_empty());
    }
}
