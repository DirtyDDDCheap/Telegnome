//! What Telegram's files take on the disk, by kind, and how long they stay.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use relm4::adw::prelude::*;
use relm4::{Sender, adw, gtk};
use tdlib_rs::enums::{self, FileType, OptionValue};
use tdlib_rs::functions;
use tdlib_rs::types::{OptionValueBoolean, OptionValueInteger, StorageStatistics};

use crate::components::form_page::button;
use crate::components::widgets::confirm;
use crate::features::settings::{SettingsMsg, toast_error};
use crate::libs::format::format_file_size;
use crate::libs::tdlib::{TdError, call, client_id, option_bool, option_integer};

const DAY: i64 = 86_400;
const FOREVER: i64 = 0;
const KEEP_TIMES: [i64; 4] = [3 * DAY, 7 * DAY, 30 * DAY, FOREVER];
const GIGABYTE: i64 = 1_000_000_000;
const NO_LIMIT: i64 = 0;
const SIZE_LIMITS: [i64; 4] = [5 * GIGABYTE, 20 * GIGABYTE, 50 * GIGABYTE, NO_LIMIT];
/// TDLib has no word for "never" and "any size": about a hundred years, and an exabyte.
const NEVER: i64 = 100 * 365 * DAY;
const ANY_SIZE: i64 = 1_000_000_000 * GIGABYTE;

const MAX_AGE: &str = "storage_max_time_from_last_access";
const MAX_SIZE: &str = "storage_max_files_size";
const MAX_COUNT: &str = "storage_max_file_count";
const IS_AUTOMATIC: &str = "use_storage_optimizer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Photos,
    Videos,
    Gifs,
    Files,
    Music,
    Voice,
    Stickers,
    Other,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Photos,
        Kind::Videos,
        Kind::Gifs,
        Kind::Files,
        Kind::Music,
        Kind::Voice,
        Kind::Stickers,
        Kind::Other,
    ];

    fn of(file: &FileType) -> Self {
        match file {
            FileType::Photo | FileType::PhotoStory | FileType::SelfDestructingPhoto => Kind::Photos,
            FileType::Video
            | FileType::VideoStory
            | FileType::LivePhotoVideo
            | FileType::SelfDestructingLivePhotoVideo
            | FileType::SelfDestructingVideo => Kind::Videos,
            FileType::Animation => Kind::Gifs,
            FileType::Document | FileType::Secret => Kind::Files,
            FileType::Audio => Kind::Music,
            FileType::VoiceNote
            | FileType::VideoNote
            | FileType::SelfDestructingVoiceNote
            | FileType::SelfDestructingVideoNote => Kind::Voice,
            FileType::Sticker => Kind::Stickers,
            _ => Kind::Other,
        }
    }

    fn title(self) -> String {
        match self {
            Kind::Photos => gettext("Photos"),
            Kind::Videos => gettext("Videos"),
            Kind::Gifs => gettext("GIFs"),
            Kind::Files => gettext("Files"),
            Kind::Music => gettext("Music"),
            Kind::Voice => gettext("Voice and Video Messages"),
            Kind::Stickers => gettext("Stickers and Emoji"),
            Kind::Other => gettext("Profile Photos and Other"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Share {
    kind: Kind,
    size: i64,
    files: Vec<FileType>,
}

/// The largest first, without the empty ones.
fn shares_of(statistics: &StorageStatistics) -> Vec<Share> {
    let mut shares: Vec<Share> = Kind::ALL
        .map(|kind| Share {
            kind,
            size: 0,
            files: Vec::new(),
        })
        .into();
    for entry in statistics
        .by_chat
        .iter()
        .flat_map(|chat| &chat.by_file_type)
    {
        let kind = Kind::of(&entry.file_type);
        if let Some(share) = shares.iter_mut().find(|share| share.kind == kind) {
            share.size += entry.size;
            if !share.files.contains(&entry.file_type) {
                share.files.push(entry.file_type.clone());
            }
        }
    }
    shares.retain(|share| share.size > 0);
    shares.sort_by_key(|share| std::cmp::Reverse(share.size));
    shares
}

pub async fn total() -> Result<i64, TdError> {
    let statistics = call(functions::get_storage_statistics_fast(client_id())).await?;
    let enums::StorageStatisticsFast::StorageStatisticsFast(statistics) = statistics;
    Ok(statistics.files_size)
}

/// `on_change` hears of files that were deleted.
pub fn page(toast: Sender<SettingsMsg>, on_change: impl Fn() + 'static) -> adw::PreferencesPage {
    let page = Page {
        usage: adw::PreferencesGroup::builder()
            .description(gettext("Calculating the size of the files…"))
            .build(),
        rows: Rc::default(),
        shares: Rc::default(),
        clear: button(&gettext("Clear")),
        toast,
        on_change: Rc::new(on_change),
    };
    page.clear.add_css_class("destructive-action");
    page.clear.set_sensitive(false);
    let clearing = page.clone();
    page.clear.connect_activated(move |row| clearing.ask(row));

    let actions = adw::PreferencesGroup::new();
    actions.add(&page.clear);
    let content = adw::PreferencesPage::new();
    content.add(&page.usage);
    content.add(&actions);
    content.add(&limits_group(page.toast.clone()));
    page.load();
    content
}

#[derive(Clone)]
struct Page {
    usage: adw::PreferencesGroup,
    rows: Rc<RefCell<Vec<adw::ActionRow>>>,
    /// With whether each is picked to be cleared.
    shares: Rc<RefCell<Vec<(Share, bool)>>>,
    clear: adw::ButtonRow,
    toast: Sender<SettingsMsg>,
    on_change: Rc<dyn Fn()>,
}

impl Page {
    fn load(&self) {
        let page = self.clone();
        relm4::spawn_local(async move {
            let request = functions::get_storage_statistics(0, client_id());
            match call(request).await {
                Ok(enums::StorageStatistics::StorageStatistics(it)) => page.show(&it),
                Err(error) => toast_error(&page.toast, &error),
            }
        });
    }

    fn show(&self, statistics: &StorageStatistics) {
        let shares = shares_of(statistics);
        let size = format_file_size(shares.iter().map(|share| share.size).sum());
        self.usage.set_description(Some(&if shares.is_empty() {
            gettext("There are no media files on this computer")
        } else {
            gettext("Media files take {size}. They stay in the Telegram cloud and can be downloaded again.")
                .replace("{size}", &size)
        }));
        for row in self.rows.take() {
            self.usage.remove(&row);
        }
        // Small, and needed all the time.
        let is_picked = |share: &Share| !matches!(share.kind, Kind::Stickers | Kind::Other);
        self.shares.replace(
            shares
                .into_iter()
                .map(|share| {
                    let is_picked = is_picked(&share);
                    (share, is_picked)
                })
                .collect(),
        );
        let rows: Vec<adw::ActionRow> = self
            .shares
            .borrow()
            .iter()
            .enumerate()
            .map(|(position, (share, is_picked))| self.share_row(position, share, *is_picked))
            .collect();
        for row in &rows {
            self.usage.add(row);
        }
        self.rows.replace(rows);
        self.update_clear();
    }

    fn share_row(&self, position: usize, share: &Share, is_picked: bool) -> adw::ActionRow {
        let check = gtk::CheckButton::builder()
            .active(is_picked)
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .title(share.kind.title())
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        row.add_suffix(
            &gtk::Label::builder()
                .label(format_file_size(share.size))
                .css_classes(["dim-label", "numeric"])
                .build(),
        );
        let page = self.clone();
        check.connect_toggled(move |check| {
            if let Some((_, is_picked)) = page.shares.borrow_mut().get_mut(position) {
                *is_picked = check.is_active();
            }
            page.update_clear();
        });
        row
    }

    fn picked(&self) -> (i64, Vec<FileType>) {
        let shares = self.shares.borrow();
        let picked = || shares.iter().filter(|(_, is_picked)| *is_picked);
        (
            picked().map(|(share, _)| share.size).sum(),
            picked()
                .flat_map(|(share, _)| share.files.clone())
                .collect(),
        )
    }

    fn update_clear(&self) {
        let (size, _) = self.picked();
        self.clear.set_sensitive(size > 0);
        self.clear.set_title(&if size > 0 {
            gettext("Clear {size}").replace("{size}", &format_file_size(size))
        } else {
            gettext("Clear")
        });
    }

    fn ask(&self, row: &adw::ButtonRow) {
        let page = self.clone();
        confirm(
            row,
            &gettext("Clear the Files?"),
            &gettext(
                "They are deleted from this computer only. All media stay in the Telegram cloud and can be downloaded again.",
            ),
            &gettext("_Clear"),
            move || page.clear(),
        );
    }

    fn clear(&self) {
        let (_, files) = self.picked();
        self.clear.set_sensitive(false);
        self.usage
            .set_description(Some(&gettext("Deleting the files…")));
        let page = self.clone();
        relm4::spawn_local(async move {
            let request = functions::optimize_storage(
                0,
                0,
                0,
                0,
                files,
                Vec::new(),
                Vec::new(),
                false,
                0,
                client_id(),
            );
            match call(request).await {
                Ok(enums::StorageStatistics::StorageStatistics(it)) => page.show(&it),
                Err(error) => {
                    toast_error(&page.toast, &error);
                    page.load();
                }
            }
            (page.on_change)();
        });
    }
}

/// How long files stay, and how many.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limits {
    age: i64,
    size: i64,
}

fn limits_group(toast: Sender<SettingsMsg>) -> adw::PreferencesGroup {
    let labels = KEEP_TIMES.map(age_label);
    let age = combo(&gettext("Keep Media"), &labels);
    let labels = SIZE_LIMITS.map(|size| match size {
        NO_LIMIT => gettext("No Limit"),
        size => format_file_size(size),
    });
    let size = combo(&gettext("Maximum Cache Size"), &labels);
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Auto-Remove Cached Media"))
        .description(gettext(
            "Media that you have not opened for this long, and the oldest above the maximum size, are removed from this computer",
        ))
        .build();
    group.add(&age);
    group.add(&size);

    relm4::spawn_local(async move {
        let limits = load_limits().await;
        select(&age, &KEEP_TIMES, limits.age);
        select(&size, &SIZE_LIMITS, limits.size);
        let (ages, sizes) = (age.clone(), size.clone());
        let save = move || {
            let limits = Limits {
                age: KEEP_TIMES[ages.selected() as usize],
                size: SIZE_LIMITS[sizes.selected() as usize],
            };
            let toast = toast.clone();
            relm4::spawn_local(async move {
                if let Err(error) = save_limits(limits).await {
                    toast_error(&toast, &error);
                }
            });
        };
        let changed = save.clone();
        age.connect_selected_notify(move |_| changed());
        size.connect_selected_notify(move |_| save());
        age.set_sensitive(true);
        size.set_sensitive(true);
    });
    group
}

fn combo(title: &str, labels: &[String]) -> adw::ComboRow {
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&labels))
        .sensitive(false)
        .build()
}

fn select(row: &adw::ComboRow, choices: &[i64], value: i64) {
    let position = choices.iter().position(|choice| *choice == value);
    row.set_selected(position.unwrap_or(choices.len() - 1) as u32);
}

fn age_label(seconds: i64) -> String {
    let days = seconds / DAY;
    match days {
        FOREVER => gettext("Forever"),
        30 => ngettext("{count} month", "{count} months", 1).replace("{count}", "1"),
        _ => ngettext("{count} day", "{count} days", days as u32)
            .replace("{count}", &days.to_string()),
    }
}

async fn load_limits() -> Limits {
    if option_bool(IS_AUTOMATIC).await != Some(true) {
        return Limits {
            age: FOREVER,
            size: NO_LIMIT,
        };
    }
    let known = |value: Option<i64>, choices: &[i64]| {
        value.filter(|value| choices.contains(value)).unwrap_or(0)
    };
    Limits {
        age: known(option_integer(MAX_AGE).await, &KEEP_TIMES),
        size: known(option_integer(MAX_SIZE).await, &SIZE_LIMITS),
    }
}

async fn save_limits(limits: Limits) -> Result<(), TdError> {
    let or = |value: i64, unlimited: i64| if value == 0 { unlimited } else { value };
    set_integer(MAX_AGE, or(limits.age, NEVER)).await?;
    set_integer(MAX_SIZE, or(limits.size, ANY_SIZE)).await?;
    // Only the two limits above count.
    set_integer(MAX_COUNT, i64::from(i32::MAX)).await?;
    let is_automatic = limits.age != FOREVER || limits.size != NO_LIMIT;
    let value = OptionValue::Boolean(OptionValueBoolean {
        value: is_automatic,
    });
    call(functions::set_option(
        IS_AUTOMATIC.to_owned(),
        Some(value),
        client_id(),
    ))
    .await
}

async fn set_integer(name: &str, value: i64) -> Result<(), TdError> {
    let value = OptionValue::Integer(OptionValueInteger { value });
    call(functions::set_option(
        name.to_owned(),
        Some(value),
        client_id(),
    ))
    .await
}

#[cfg(test)]
mod tests {
    use tdlib_rs::types::{StorageStatisticsByChat, StorageStatisticsByFileType};

    use super::*;

    fn entry(file_type: FileType, size: i64) -> StorageStatisticsByFileType {
        StorageStatisticsByFileType {
            file_type,
            size,
            count: 1,
        }
    }

    #[test]
    fn shares_are_summed_over_chats() {
        let chat = |by_file_type| StorageStatisticsByChat {
            by_file_type,
            ..Default::default()
        };
        let statistics = StorageStatistics {
            by_chat: vec![
                chat(vec![entry(FileType::Photo, 5), entry(FileType::Video, 0)]),
                chat(vec![
                    entry(FileType::Photo, 2),
                    entry(FileType::VoiceNote, 4),
                    entry(FileType::VideoNote, 6),
                ]),
            ],
            ..Default::default()
        };
        let shares: Vec<_> = shares_of(&statistics)
            .into_iter()
            .map(|share| (share.kind, share.size, share.files.len()))
            .collect();
        assert_eq!(shares, [(Kind::Voice, 10, 2), (Kind::Photos, 7, 1)]);
    }
}
