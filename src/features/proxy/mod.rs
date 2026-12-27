//! Proxy servers on the way to Telegram. Each account's client has a list of its own; they
//! are kept alike, with the shown account's list as the one that counts.

mod editor;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{self, ProxyType};
use tdlib_rs::functions;
use tdlib_rs::types::{AddedProxy, Proxy};

use crate::components::widgets::icon_button;
use crate::libs::tdlib::{self, TdError, call};

const WIDTH: i32 = 460;
const HEIGHT: i32 = 560;

pub async fn is_on() -> Result<bool, TdError> {
    let proxies = load(tdlib::client_id()).await?;
    Ok(proxies.iter().any(|proxy| proxy.is_enabled))
}

/// A new account goes the way of the others from its first connection on.
pub async fn copy(from: i32, to: i32) {
    let Ok(proxies) = load(from).await else {
        return;
    };
    for added in proxies {
        tdlib::run(functions::add_proxy(
            added.proxy,
            added.is_enabled,
            added.comment,
            to,
        ))
        .await;
    }
}

pub fn present(parent: &impl IsA<gtk::Widget>, on_change: impl Fn() + 'static) {
    let list = List::new(on_change);
    list.dialog.present(Some(parent));
    list.load();
}

/// What a link to a proxy leads to.
pub fn ask_to_add(
    parent: &impl IsA<gtk::Widget>,
    proxy: Proxy,
    on_error: impl Fn(TdError) + 'static,
) {
    let mut lines = vec![
        gettext("Server: {server}").replace("{server}", &proxy.server),
        gettext("Port: {port}").replace("{port}", &proxy.port.to_string()),
    ];
    if matches!(proxy.r#type, ProxyType::Mtproto(_)) {
        lines.push(String::new());
        lines.push(sponsor_note());
    }
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Do you want to use this proxy?")),
        Some(&lines.join("\n")),
    );
    dialog.add_responses(&[
        ("cancel", &gettext("_Cancel")),
        ("connect", &gettext("Connect")),
    ]);
    dialog.set_response_appearance("connect", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("connect"));
    dialog.set_close_response("cancel");
    let on_error = Rc::new(on_error);
    dialog.connect_response(Some("connect"), move |_, _| {
        let (proxy, on_error) = (proxy.clone(), on_error.clone());
        relm4::spawn_local(async move {
            if let Err(error) = add(proxy, None).await {
                on_error(error);
            }
        });
    });
    dialog.present(Some(parent));
}

fn sponsor_note() -> String {
    gettext(
        "The proxy may display a sponsored channel in your chat list. This doesn't reveal any of your Telegram traffic.",
    )
}

async fn load(client: i32) -> Result<Vec<AddedProxy>, TdError> {
    let enums::AddedProxies::AddedProxies(added) = call(functions::get_proxies(client)).await?;
    Ok(added.proxies)
}

/// Uses `proxy` from now on, in place of `replaced`.
async fn add(proxy: Proxy, replaced: Option<Proxy>) -> Result<(), TdError> {
    let mut result = Ok(());
    for client in clients() {
        let added = functions::add_proxy(proxy.clone(), true, String::new(), client);
        if let Err(error) = call(added).await {
            result = Err(error);
        } else if let Some(replaced) = replaced.as_ref().filter(|old| **old != proxy) {
            remove_from(replaced, client).await?;
        }
    }
    result
}

async fn remove(proxy: &Proxy) -> Result<(), TdError> {
    for client in clients() {
        remove_from(proxy, client).await?;
    }
    Ok(())
}

async fn remove_from(proxy: &Proxy, client: i32) -> Result<(), TdError> {
    for added in load(client).await? {
        if added.proxy == *proxy {
            call(functions::remove_proxy(added.id, client)).await?;
        }
    }
    Ok(())
}

async fn turn_off() -> Result<(), TdError> {
    for client in clients() {
        call(functions::disable_proxy(client)).await?;
    }
    Ok(())
}

/// The shown one first: its errors are the ones to tell of.
fn clients() -> Vec<i32> {
    let shown = tdlib::client_id();
    let mut clients = tdlib::clients();
    clients.sort_by_key(|client| *client != shown);
    clients
}

#[derive(Clone)]
struct List {
    dialog: adw::Dialog,
    navigation: adw::NavigationView,
    toasts: adw::ToastOverlay,
    is_used: adw::SwitchRow,
    /// Set while the switch follows the list instead of the user.
    is_loading: Rc<Cell<bool>>,
    group: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<adw::ActionRow>>>,
    /// Never shown: a check button alone in its group would be a square one that can be unticked.
    group_leader: gtk::CheckButton,
    proxies: Rc<RefCell<Vec<AddedProxy>>>,
    on_change: Rc<dyn Fn()>,
}

impl List {
    fn new(on_change: impl Fn() + 'static) -> Self {
        let navigation = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&navigation));
        let dialog = adw::Dialog::builder()
            .title(gettext("Proxy"))
            .child(&toasts)
            .content_width(WIDTH)
            .content_height(HEIGHT)
            .build();
        let is_used = adw::SwitchRow::builder()
            .title(gettext("Use Proxy"))
            .sensitive(false)
            .build();
        let list = Self {
            dialog,
            navigation,
            toasts,
            is_used,
            is_loading: Rc::default(),
            group: adw::PreferencesGroup::new(),
            rows: Rc::default(),
            group_leader: gtk::CheckButton::new(),
            proxies: Rc::default(),
            on_change: Rc::new(on_change),
        };

        let top = adw::PreferencesGroup::builder()
            .description(gettext(
                "Reaches Telegram through another server, where the direct way is closed",
            ))
            .build();
        top.add(&list.is_used);
        let add = adw::ButtonRow::builder()
            .title(gettext("Add Proxy"))
            .start_icon_name("list-add-symbolic")
            .build();
        let actions = adw::PreferencesGroup::new();
        actions.add(&add);
        let page = adw::PreferencesPage::new();
        page.add(&top);
        page.add(&list.group);
        page.add(&actions);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&page));
        list.navigation
            .push(&adw::NavigationPage::new(&view, &gettext("Proxy")));

        let opened = list.clone();
        add.connect_activated(move |_| opened.edit(None));
        let switched = list.clone();
        list.is_used.connect_active_notify(move |row| {
            if !switched.is_loading.get() {
                switched.switch(row.is_active());
            }
        });
        list
    }

    fn load(&self) {
        let list = self.clone();
        relm4::spawn_local(async move {
            match load(tdlib::client_id()).await {
                Ok(proxies) => list.show(proxies),
                Err(error) => list.toast(&error),
            }
        });
    }

    fn show(&self, proxies: Vec<AddedProxy>) {
        self.is_loading.set(true);
        self.is_used
            .set_active(proxies.iter().any(|proxy| proxy.is_enabled));
        self.is_used.set_sensitive(!proxies.is_empty());
        self.is_loading.set(false);

        for row in self.rows.take() {
            self.group.remove(&row);
        }
        self.group.set_visible(!proxies.is_empty());
        let mut rows = Vec::new();
        for added in &proxies {
            let (row, check) = self.row(&added.proxy, added.is_enabled);
            check.set_group(Some(&self.group_leader));
            self.group.add(&row);
            rows.push(row);
        }
        self.rows.replace(rows);
        self.proxies.replace(proxies);
    }

    fn row(&self, proxy: &Proxy, is_enabled: bool) -> (adw::ActionRow, gtk::CheckButton) {
        let check = gtk::CheckButton::builder()
            .active(is_enabled)
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .title(format!("{}:{}", proxy.server, proxy.port))
            .use_markup(false)
            .subtitle(status(proxy, &gettext("checking…")))
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        let edit = icon_button("ggram-edit-symbolic", &gettext("Edit"));
        let delete = icon_button("ggram-delete-symbolic", &gettext("Delete"));
        for button in [&edit, &delete] {
            button.add_css_class("circular");
            button.set_valign(gtk::Align::Center);
            row.add_suffix(button);
        }

        let (list, picked) = (self.clone(), proxy.clone());
        check.connect_toggled(move |check| {
            if check.is_active() {
                list.commit(add(picked.clone(), None));
            }
        });
        let (list, edited) = (self.clone(), proxy.clone());
        edit.connect_clicked(move |_| list.edit(Some(edited.clone())));
        let (list, deleted) = (self.clone(), proxy.clone());
        delete.connect_clicked(move |_| {
            let deleted = deleted.clone();
            list.commit(async move { remove(&deleted).await });
        });

        let (proxy, shown) = (proxy.clone(), row.downgrade());
        relm4::spawn_local(async move {
            let ping = call(functions::ping_proxy(
                Some(proxy.clone()),
                tdlib::client_id(),
            ))
            .await;
            if let Some(row) = shown.upgrade() {
                row.set_subtitle(&status(&proxy, &ping_label(ping)));
            }
        });
        (row, check)
    }

    fn switch(&self, is_on: bool) {
        if !is_on {
            self.commit(turn_off());
            return;
        }
        let last = self
            .proxies
            .borrow()
            .iter()
            .max_by_key(|proxy| proxy.last_used_date)
            .map(|added| added.proxy.clone());
        if let Some(proxy) = last {
            self.commit(add(proxy, None));
        }
    }

    fn edit(&self, proxy: Option<Proxy>) {
        let (list, replaced) = (self.clone(), proxy.clone());
        let page = editor::page(proxy, move |proxy| {
            list.navigation.pop();
            list.commit(add(proxy, replaced.clone()));
        });
        self.navigation.push(&page);
    }

    fn commit(&self, change: impl Future<Output = Result<(), TdError>> + 'static) {
        let list = self.clone();
        relm4::spawn_local(async move {
            if let Err(error) = change.await {
                list.toast(&error);
            }
            list.load();
            (list.on_change)();
        });
    }

    fn toast(&self, error: &TdError) {
        self.toasts.add_toast(
            adw::Toast::builder()
                .title(error.to_string())
                .use_markup(false)
                .build(),
        );
    }
}

fn status(proxy: &Proxy, state: &str) -> String {
    format!("{} · {state}", editor::Kind::of(proxy).title())
}

fn ping_label(ping: Result<enums::Seconds, TdError>) -> String {
    match ping {
        Ok(enums::Seconds::Seconds(ping)) => gettext("available (ping: {ms} ms)")
            .replace("{ms}", &format!("{:.0}", ping.seconds * 1000.0)),
        Err(_) => gettext("unavailable"),
    }
}
