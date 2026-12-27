//! What is downloaded by itself in one kind of chats.

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};

use crate::libs::format::format_file_size;
use crate::modules::auto_download::{AutoDownload, Kind, LIMITS, Place, Rule};
use crate::modules::preferences;

pub fn title_of(place: Place) -> String {
    match place {
        Place::PrivateChats => gettext("Private Chats"),
        Place::Groups => gettext("Groups"),
        Place::Channels => gettext("Channels"),
    }
}

fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::Photos => gettext("Photos"),
        Kind::Videos => gettext("Videos"),
        Kind::Files => gettext("Files"),
    }
}

/// Such as "Photos, Videos up to 10 MB".
pub fn summary(settings: &AutoDownload, place: Place) -> String {
    let parts: Vec<String> = Kind::ALL
        .into_iter()
        .map(|kind| (kind, settings.rule(place, kind)))
        .filter(|(_, rule)| rule.is_on)
        .map(|(kind, rule)| match rule.limit {
            Some(limit) => gettext("{files} up to {size}")
                .replace("{files}", &kind_name(kind))
                .replace("{size}", &size_name(Some(limit))),
            None => kind_name(kind),
        })
        .collect();
    if parts.is_empty() {
        gettext("Off")
    } else {
        parts.join(", ")
    }
}

fn size_name(limit: Option<i64>) -> String {
    match limit {
        Some(limit) => format_file_size(limit).replace(".0 ", " "),
        None => gettext("Unlimited"),
    }
}

pub fn page(place: Place, on_change: impl Fn() + Clone + 'static) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = preferences::load().auto_download;
    for kind in Kind::ALL {
        page.add(&group(
            place,
            kind,
            settings.rule(place, kind),
            on_change.clone(),
        ));
    }
    page
}

fn group(
    place: Place,
    kind: Kind,
    rule: Rule,
    on_change: impl Fn() + Clone + 'static,
) -> adw::PreferencesGroup {
    let switch = adw::SwitchRow::builder()
        .title(kind_name(kind))
        .active(rule.is_on)
        .build();
    if kind == Kind::Videos {
        switch.set_subtitle(&gettext("Also GIFs and video messages"));
    }
    let limit = limit_row(rule.limit, {
        let on_change = on_change.clone();
        move |limit| {
            preferences::update(|it| it.auto_download.rule_mut(place, kind).limit = limit);
            on_change();
        }
    });
    switch
        .bind_property("active", &limit, "sensitive")
        .sync_create()
        .build();
    switch.connect_active_notify(move |row| {
        let is_on = row.is_active();
        preferences::update(|it| it.auto_download.rule_mut(place, kind).is_on = is_on);
        on_change();
    });
    let group = adw::PreferencesGroup::new();
    group.add(&switch);
    group.add(&limit);
    group
}

fn limit_row(limit: Option<i64>, on_pick: impl Fn(Option<i64>) + 'static) -> adw::PreferencesRow {
    let name = gettext("Limit by Size");
    let title = gtk::Label::new(Some(&name));
    let last = LIMITS.len() - 1;
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, last as f64, 1.0);
    scale.set_round_digits(0);
    scale.set_hexpand(true);
    scale.update_property(&[gtk::accessible::Property::Label(&name)]);
    for step in 0..=last {
        scale.add_mark(step as f64, gtk::PositionType::Bottom, None);
    }
    // Of one width, or the slider would move away under the pointer.
    let size = gtk::Label::builder()
        .css_classes(["dim-label", "numeric"])
        .width_chars(12)
        .xalign(1.0)
        .build();
    let describe = {
        let size = size.clone();
        move |scale: &gtk::Scale, limit: Option<i64>| {
            let text = size_name(limit);
            size.set_label(&text);
            scale.update_property(&[gtk::accessible::Property::ValueText(&text)]);
        }
    };
    let step = LIMITS
        .iter()
        .position(|step| *step == limit)
        .unwrap_or(last);
    scale.set_value(step as f64);
    describe(&scale, limit);
    scale.connect_value_changed(move |scale| {
        let step = (scale.value().round().max(0.0) as usize).min(last);
        describe(scale, LIMITS[step]);
        on_pick(LIMITS[step]);
    });

    let line = gtk::Box::builder()
        .spacing(12)
        .margin_start(12)
        .margin_end(12)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    line.append(&title);
    line.append(&scale);
    line.append(&size);
    adw::PreferencesRow::builder()
        .title(&name)
        .child(&line)
        .activatable(false)
        .focusable(false)
        .build()
}
