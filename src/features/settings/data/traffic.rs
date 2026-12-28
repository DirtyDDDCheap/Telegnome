//! How much was sent and received, by kind.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{self, FileType, NetworkStatisticsEntry};
use tdlib_rs::functions;
use tdlib_rs::types::NetworkStatistics;

use crate::components::form_page::button;
use crate::components::widgets::confirm;
use crate::features::settings::{SettingsMsg, toast_error};
use crate::libs::format::{format_file_size, full_date};
use crate::libs::tdlib::{TdError, call, client_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Messages,
    Photos,
    Videos,
    Audio,
    Files,
}

impl Kind {
    const ALL: [Kind; 5] = [
        Kind::Messages,
        Kind::Photos,
        Kind::Videos,
        Kind::Audio,
        Kind::Files,
    ];

    fn of(file: Option<&FileType>) -> Self {
        let Some(file) = file else {
            return Kind::Messages;
        };
        match file {
            FileType::None => Kind::Messages,
            FileType::Photo
            | FileType::PhotoStory
            | FileType::ProfilePhoto
            | FileType::SelfDestructingPhoto
            | FileType::Thumbnail
            | FileType::Wallpaper => Kind::Photos,
            FileType::Animation
            | FileType::LivePhotoVideo
            | FileType::SelfDestructingLivePhotoVideo
            | FileType::SelfDestructingVideo
            | FileType::SelfDestructingVideoNote
            | FileType::Video
            | FileType::VideoNote
            | FileType::VideoStory => Kind::Videos,
            FileType::Audio
            | FileType::NotificationSound
            | FileType::SelfDestructingVoiceNote
            | FileType::VoiceNote => Kind::Audio,
            _ => Kind::Files,
        }
    }

    fn title(self) -> String {
        match self {
            Kind::Messages => gettext("Messages"),
            Kind::Photos => gettext("Photos"),
            Kind::Videos => gettext("Videos"),
            Kind::Audio => gettext("Audio"),
            Kind::Files => gettext("Files"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Traffic {
    sent: i64,
    received: i64,
}

impl Traffic {
    fn total(self) -> i64 {
        self.sent + self.received
    }
}

/// In the order of [`Kind::ALL`].
fn traffic_of(statistics: &NetworkStatistics) -> [Traffic; Kind::ALL.len()] {
    Kind::ALL.map(|kind| {
        let mut traffic = Traffic::default();
        for entry in &statistics.entries {
            if let NetworkStatisticsEntry::File(entry) = entry
                && Kind::of(entry.file_type.as_ref()) == kind
            {
                traffic.sent += entry.sent_bytes;
                traffic.received += entry.received_bytes;
            }
        }
        traffic
    })
}

async fn load() -> Result<NetworkStatistics, TdError> {
    let request = functions::get_network_statistics(false, client_id());
    let enums::NetworkStatistics::NetworkStatistics(statistics) = call(request).await?;
    Ok(statistics)
}

pub async fn total() -> Result<i64, TdError> {
    let traffic = traffic_of(&load().await?);
    Ok(traffic.iter().map(|traffic| traffic.total()).sum())
}

/// `on_change` hears of a reset.
pub fn page(toast: Sender<SettingsMsg>, on_change: impl Fn() + 'static) -> adw::PreferencesPage {
    let page = Page {
        usage: adw::PreferencesGroup::new(),
        rows: Rc::default(),
        reset: button(&gettext("Reset Statistics")),
        toast,
        on_change: Rc::new(on_change),
    };
    page.reset.add_css_class("destructive-action");
    page.reset.set_sensitive(false);
    let asking = page.clone();
    page.reset.connect_activated(move |row| {
        let page = asking.clone();
        confirm(
            row,
            &gettext("Reset Statistics?"),
            &gettext("Are you sure you want to reset statistics?"),
            &gettext("_Reset"),
            move || page.reset(),
        );
    });

    let actions = adw::PreferencesGroup::new();
    actions.add(&page.reset);
    let content = adw::PreferencesPage::new();
    content.add(&page.usage);
    content.add(&actions);
    page.load();
    content
}

#[derive(Clone)]
struct Page {
    usage: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<adw::ExpanderRow>>>,
    reset: adw::ButtonRow,
    toast: Sender<SettingsMsg>,
    on_change: Rc<dyn Fn()>,
}

impl Page {
    fn load(&self) {
        let page = self.clone();
        relm4::spawn_local(async move {
            match load().await {
                Ok(statistics) => page.show(&statistics),
                Err(error) => toast_error(&page.toast, &error),
            }
        });
    }

    fn show(&self, statistics: &NetworkStatistics) {
        let traffic = traffic_of(statistics);
        let total: i64 = traffic.iter().map(|traffic| traffic.total()).sum();
        let since = match statistics.since_date {
            0 => gettext("Network usage since you've logged in on this device"),
            date => gettext("Network usage since {date}").replace("{date}", &full_date(date)),
        };
        self.usage.set_title(&format_file_size(total));
        self.usage.set_description(Some(&since));
        self.reset.set_sensitive(total > 0);
        for row in self.rows.take() {
            self.usage.remove(&row);
        }
        let rows = Kind::ALL.iter().zip(traffic).map(|(kind, traffic)| {
            let row = kind_row(*kind, traffic);
            self.usage.add(&row);
            row
        });
        let rows = rows.collect();
        self.rows.replace(rows);
    }

    fn reset(&self) {
        let page = self.clone();
        relm4::spawn_local(async move {
            if let Err(error) = call(functions::reset_network_statistics(client_id())).await {
                toast_error(&page.toast, &error);
            }
            page.load();
            (page.on_change)();
        });
    }
}

fn kind_row(kind: Kind, traffic: Traffic) -> adw::ExpanderRow {
    let row = adw::ExpanderRow::builder()
        .title(kind.title())
        .sensitive(traffic.total() > 0)
        .build();
    row.add_suffix(&size_label(traffic.total()));
    for (title, size) in [
        (gettext("Data Sent"), traffic.sent),
        (gettext("Data Received"), traffic.received),
    ] {
        let detail = adw::ActionRow::builder().title(title).build();
        detail.add_suffix(&size_label(size));
        row.add_row(&detail);
    }
    row
}

fn size_label(size: i64) -> gtk::Label {
    gtk::Label::builder()
        .label(format_file_size(size))
        .css_classes(["dim-label", "numeric"])
        .build()
}

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::NetworkType;
    use tdlib_rs::types::NetworkStatisticsEntryFile;

    use super::*;

    #[test]
    fn kinds_are_summed_over_networks() {
        let entry = |file_type, network_type, sent_bytes, received_bytes| {
            NetworkStatisticsEntry::File(NetworkStatisticsEntryFile {
                file_type,
                network_type,
                sent_bytes,
                received_bytes,
            })
        };
        let statistics = NetworkStatistics {
            since_date: 0,
            entries: vec![
                entry(None, NetworkType::WiFi, 1, 2),
                entry(Some(FileType::None), NetworkType::Other, 10, 20),
                entry(Some(FileType::Sticker), NetworkType::WiFi, 0, 7),
            ],
        };
        let traffic = traffic_of(&statistics);
        let of = |sent, received| Traffic { sent, received };
        assert_eq!(
            traffic,
            [of(11, 22), of(0, 0), of(0, 0), of(0, 0), of(0, 7)]
        );
    }
}
