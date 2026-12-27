//! The fields of one proxy.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, glib};
use tdlib_rs::enums::{HttpUrl, InternalLinkType, ProxyType};
use tdlib_rs::functions;
use tdlib_rs::types::{
    InternalLinkTypeProxy, Proxy, ProxyTypeHttp, ProxyTypeMtproto, ProxyTypeSocks5,
};

use super::sponsor_note;
use crate::components::form_page::{button, entry, focus, group_of, password, say_wrong};
use crate::libs::tdlib::{call, client_id};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Socks5,
    Http,
    Mtproto,
    /// Telegram's kind that needs a browser: shown, and left as it is.
    Web,
}

impl Kind {
    const EDITED: [Kind; 3] = [Kind::Socks5, Kind::Http, Kind::Mtproto];

    pub fn of(proxy: &Proxy) -> Self {
        match proxy.r#type {
            ProxyType::Http(_) => Kind::Http,
            ProxyType::Mtproto(_) => Kind::Mtproto,
            ProxyType::Web(_) => Kind::Web,
            ProxyType::Socks5(_) => Kind::Socks5,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Socks5 => "SOCKS5",
            Kind::Http => "HTTP",
            Kind::Mtproto => "MTProto",
            Kind::Web => "WEB",
        }
    }
}

#[derive(Clone)]
struct Form {
    kind: adw::ComboRow,
    server: adw::EntryRow,
    port: adw::EntryRow,
    user: adw::EntryRow,
    password: adw::PasswordEntryRow,
    secret: adw::EntryRow,
}

pub fn page(proxy: Option<Proxy>, on_save: impl Fn(Proxy) + 'static) -> adw::NavigationPage {
    let titles = Kind::EDITED.map(Kind::title);
    let form = Form {
        kind: adw::ComboRow::builder()
            .title(gettext("Proxy Type"))
            .model(&gtk::StringList::new(&titles))
            .build(),
        server: entry(&gettext("Server")),
        port: entry(&gettext("Port")),
        user: entry(&gettext("Username (optional)")),
        password: password(&gettext("Password (optional)")),
        secret: entry(&gettext("Secret")),
    };
    form.port.set_input_purpose(gtk::InputPurpose::Digits);

    let paste = button(&gettext("Paste Link From Clipboard"));
    let link = adw::PreferencesGroup::new();
    link.add(&paste);
    let connection = adw::PreferencesGroup::new();
    connection.add(&form.kind);
    connection.add(&form.server);
    connection.add(&form.port);
    let credentials = adw::PreferencesGroup::new();
    credentials.add(&form.user);
    credentials.add(&form.password);
    credentials.add(&form.secret);

    let content = adw::PreferencesPage::new();
    content.add(&link);
    content.add(&connection);
    content.add(&credentials);
    if proxy.is_some() {
        let copy = button(&gettext("Copy Link"));
        let shared = form.clone();
        copy.connect_activated(move |row| {
            if let Some(proxy) = shared.read() {
                copy_link(row, proxy);
            }
        });
        content.add(&group_of(&[&copy]));
    }

    let (shown, group) = (form.clone(), credentials.clone());
    let follow_kind = move || {
        let is_mtproto = shown.kind() == Kind::Mtproto;
        shown.user.set_visible(!is_mtproto);
        shown.password.set_visible(!is_mtproto);
        shown.secret.set_visible(is_mtproto);
        group.set_description(is_mtproto.then(sponsor_note).as_deref());
    };
    follow_kind();
    form.kind.connect_selected_notify(move |_| follow_kind());
    let title = if proxy.is_some() {
        gettext("Edit Proxy")
    } else {
        gettext("Add Proxy")
    };
    if let Some(proxy) = &proxy {
        form.fill(proxy);
    }
    let pasted = form.clone();
    paste.connect_activated(move |row| pasted.paste(row));

    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .css_classes(["suggested-action"])
        .build();
    let saved = form.clone();
    save.connect_clicked(move |_| {
        if let Some(proxy) = saved.read() {
            on_save(proxy);
        }
    });
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    focus(&form.server);
    adw::NavigationPage::new(&view, &title)
}

impl Form {
    fn kind(&self) -> Kind {
        Kind::EDITED[self.kind.selected() as usize]
    }

    fn fill(&self, proxy: &Proxy) {
        let kind = Kind::of(proxy);
        let position = Kind::EDITED.iter().position(|it| *it == kind);
        self.kind.set_selected(position.unwrap_or_default() as u32);
        self.server.set_text(&proxy.server);
        self.port.set_text(&proxy.port.to_string());
        let (user, password, secret) = match &proxy.r#type {
            ProxyType::Socks5(it) => (&*it.username, &*it.password, ""),
            ProxyType::Http(it) => (&*it.username, &*it.password, ""),
            ProxyType::Mtproto(it) => ("", "", &*it.secret),
            ProxyType::Web(it) => ("", "", &*it.secret),
        };
        self.user.set_text(user);
        self.password.set_text(password);
        self.secret.set_text(secret);
    }

    /// Marks what is missing.
    fn read(&self) -> Option<Proxy> {
        let text = |row: &adw::EntryRow| row.text().trim().to_owned();
        let server = text(&self.server);
        if server.is_empty() {
            say_wrong(&self.server, &gettext("Enter the server"));
            return None;
        }
        let Some(port) = text(&self.port)
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
        else {
            say_wrong(&self.port, &gettext("Enter a port from 1 to 65535"));
            return None;
        };
        let (username, password) = (text(&self.user), self.password.text().to_string());
        let kind = match self.kind() {
            Kind::Socks5 => ProxyType::Socks5(ProxyTypeSocks5 { username, password }),
            Kind::Http => ProxyType::Http(ProxyTypeHttp {
                username,
                password,
                http_only: false,
            }),
            Kind::Mtproto | Kind::Web => {
                let secret = text(&self.secret);
                if secret.is_empty() {
                    say_wrong(&self.secret, &gettext("Enter the secret"));
                    return None;
                }
                ProxyType::Mtproto(ProxyTypeMtproto { secret })
            }
        };
        Some(Proxy {
            server,
            port: port.into(),
            r#type: kind,
        })
    }

    fn paste(&self, row: &adw::ButtonRow) {
        let (form, row) = (self.clone(), row.clone());
        relm4::spawn_local(async move {
            let text = row.clipboard().read_text_future().await.ok().flatten();
            let link = text.map(|text| text.trim().to_owned()).unwrap_or_default();
            let kind = functions::get_internal_link_type(link, client_id()).await;
            if let Ok(InternalLinkType::Proxy(InternalLinkTypeProxy { proxy: Some(proxy) })) = kind
            {
                form.fill(&proxy);
            } else {
                row.set_title(&gettext("No Proxy Link in the Clipboard"));
                glib::timeout_future_seconds(2).await;
                row.set_title(&gettext("Paste Link From Clipboard"));
            }
        });
    }
}

fn copy_link(row: &adw::ButtonRow, proxy: Proxy) {
    let row = row.clone();
    relm4::spawn_local(async move {
        let kind = InternalLinkType::Proxy(InternalLinkTypeProxy { proxy: Some(proxy) });
        let link = functions::get_internal_link(kind, true, client_id());
        let title = match call(link).await {
            Ok(HttpUrl::HttpUrl(link)) => {
                row.clipboard().set_text(&link.url);
                gettext("Link Copied")
            }
            Err(error) => error.to_string(),
        };
        row.set_title(&title);
        glib::timeout_future_seconds(2).await;
        row.set_title(&gettext("Copy Link"));
    });
}
