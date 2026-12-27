//! The card with the sound that plays, under the header of every page.

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;

use super::{Change, Status, playlist};
use crate::components::thumbnail::Thumbnail;
use crate::components::widgets::icon_button;
use crate::libs::format::format_duration;

/// The speed and the volume need this much room besides the name.
const WIDE: f64 = 480.0;
const HEIGHT: i32 = 48;
const COVER: i32 = 36;

/// A new bar; it shows itself while there is a sound.
pub fn bar() -> gtk::Widget {
    let previous = icon_button("ggram-previous-symbolic", &gettext("Previous"));
    previous.connect_clicked(|_| super::previous());
    let play = icon_button("ggram-play-symbolic", &gettext("Play"));
    play.connect_clicked(|_| match super::status() {
        Status::Loading => super::stop(),
        _ => super::toggle(),
    });
    let next = icon_button("ggram-next-symbolic", &gettext("Next"));
    next.connect_clicked(|_| super::next());

    let title = label("player-title");
    let artist = label("player-artist");
    let names = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    names.append(&title);
    names.append(&artist);
    let cover = Thumbnail::sized(COVER);
    let song = gtk::Box::builder().spacing(8).build();
    song.append(&cover.root);
    song.append(&names);
    let track = gtk::Button::builder()
        .child(&song)
        .hexpand(true)
        .action_name("win.show-playing")
        .tooltip_text(gettext("Show in Chat"))
        .css_classes(["flat", "player-track"])
        .build();

    // Not the button's own label, which comes with an arrow.
    let speed_label = gtk::Label::new(None);
    let speed = speed_button();
    speed.set_child(Some(&speed_label));
    let volume = volume_button();
    let list = playlist::button();
    let close = icon_button("ggram-close-symbolic", &gettext("Close"));
    close.connect_clicked(|_| super::stop());

    let row = gtk::Box::builder().css_classes(["player-row"]).build();
    for button in [&previous, &play, &next] {
        row.append(button);
    }
    row.append(&track);
    row.append(&speed);
    row.append(&volume);
    row.append(&list);
    row.append(&close);

    let line = seek_line();
    let card = gtk::Overlay::builder()
        .child(&row)
        .css_classes(["player-bar"])
        .build();
    card.add_overlay(&line);

    let root = adw::BreakpointBin::builder()
        .child(&card)
        .width_request(1)
        .height_request(HEIGHT)
        .css_classes(["player-slot"])
        .visible(false)
        .build();
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        WIDE,
        adw::LengthUnit::Px,
    ));
    narrow.add_setter(&speed, "visible", Some(&false.to_value()));
    narrow.add_setter(&volume, "visible", Some(&false.to_value()));
    root.add_breakpoint(narrow);

    let refresh = {
        let root = root.downgrade();
        move |change| {
            let Some(root) = root.upgrade() else { return };
            if change == Change::Position {
                if root.is_mapped() {
                    move_line(&line);
                }
                return;
            }
            let Some(playing) = super::track() else {
                root.set_visible(false);
                return;
            };
            cover.set_round(playing.is_video);
            cover.show(playing.cover.as_ref());
            title.set_label(&playing.title);
            title.set_visible(!playing.title.is_empty());
            artist.set_label(&playing.artist);
            artist.set_visible(!playing.artist.is_empty());
            let can_show = playing.origin.is_some();
            track.set_can_target(can_show);
            track.set_focusable(can_show);

            let (icon, name) = match super::status() {
                Status::Playing => ("ggram-pause-symbolic", gettext("Pause")),
                Status::Loading => ("ggram-stop-symbolic", gettext("Stop")),
                _ => ("ggram-play-symbolic", gettext("Play")),
            };
            play.set_icon_name(icon);
            play.set_tooltip_text(Some(&name));
            play.update_property(&[gtk::accessible::Property::Label(&name)]);
            previous.set_sensitive(super::can_step(false));
            next.set_sensitive(super::can_step(true));
            speed_label.set_label(&speed_text(super::rate()));
            set_class(&speed_label, "dimmed", super::rate() == 1.0);
            volume.set_icon_name(volume_icon());
            list.set_visible(playing.is_music && playing.origin.is_some());
            line.set_sensitive(super::status() != Status::Loading);
            move_line(&line);
            root.set_visible(true);
        }
    };
    refresh(Change::State);
    super::observe(&root, refresh);
    root.upcast()
}

fn label(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .single_line_mode(true)
        .css_classes([class])
        .build()
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, is_set: bool) {
    if is_set {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

fn move_line(line: &gtk::Scale) {
    let length = super::duration().as_secs_f64();
    let fraction = if length > 0.0 {
        super::position().as_secs_f64() / length
    } else {
        0.0
    };
    line.set_value(fraction);
}

/// Along the card's lower edge; it grows under the pointer.
fn seek_line() -> gtk::Scale {
    let line = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    line.set_valign(gtk::Align::End);
    line.set_has_tooltip(true);
    line.add_css_class("player-line");
    line.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Playback Position",
    ))]);
    line.connect_change_value(|line, _, value| {
        let value = value.clamp(0.0, 1.0);
        line.set_value(value);
        super::seek(super::duration().mul_f64(value));
        gtk::glib::Propagation::Stop
    });
    line.connect_query_tooltip(|line, x, _, _, tooltip| {
        let trough = line.range_rect();
        let along = f64::from(x - trough.x()) / f64::from(trough.width().max(1));
        let length = super::duration();
        let seconds = |time: std::time::Duration| i32::try_from(time.as_secs()).unwrap_or(0);
        tooltip.set_text(Some(&format!(
            "{} / {}",
            format_duration(seconds(length.mul_f64(along.clamp(0.0, 1.0)))),
            format_duration(seconds(length)),
        )));
        true
    });
    line
}

fn speed_text(rate: f64) -> String {
    format!("{rate:.1}×")
}

fn speed_button() -> gtk::MenuButton {
    let scale = popover_scale(super::RATES, 0.1, &gettext("Playback Speed"));
    scale.add_mark(1.0, gtk::PositionType::Bottom, None);
    scale.connect_change_value(|scale, _, value| {
        // In steps, or no speed is ever exactly the normal one.
        let value = ((value * 10.0).round() / 10.0).clamp(super::RATES.0, super::RATES.1);
        scale.set_value(value);
        super::set_rate(value);
        gtk::glib::Propagation::Stop
    });
    let reset = gtk::Button::builder()
        .label(gettext("Set to Default"))
        .css_classes(["flat"])
        .build();
    reset.connect_clicked({
        let scale = scale.downgrade();
        move |_| {
            super::set_rate(1.0);
            if let Some(scale) = scale.upgrade() {
                scale.set_value(1.0);
            }
        }
    });
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    content.append(&scale);
    content.append(&reset);

    let button = popover_button(&content, &gettext("Playback Speed"));
    button.add_css_class("player-speed");
    if let Some(popover) = button.popover() {
        popover.connect_show(move |_| scale.set_value(super::rate()));
    }
    button
}

fn volume_icon() -> &'static str {
    if super::volume() == 0.0 {
        "ggram-volume-off-symbolic"
    } else {
        "ggram-volume-symbolic"
    }
}

fn volume_button() -> gtk::MenuButton {
    let scale = popover_scale((0.0, 1.0), 0.05, &gettext("Volume"));
    scale.connect_change_value(|scale, _, value| {
        let value = value.clamp(0.0, 1.0);
        scale.set_value(value);
        super::set_volume(value);
        gtk::glib::Propagation::Stop
    });
    let button = popover_button(&scale, &gettext("Volume"));
    if let Some(popover) = button.popover() {
        popover.connect_show(move |_| scale.set_value(super::volume()));
    }
    button
}

fn popover_scale(range: (f64, f64), step: f64, name: &str) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, range.0, range.1, step);
    scale.set_width_request(180);
    scale.update_property(&[gtk::accessible::Property::Label(name)]);
    scale
}

pub(super) fn popover_button(content: &impl IsA<gtk::Widget>, name: &str) -> gtk::MenuButton {
    let popover = gtk::Popover::builder().child(content).build();
    let button = gtk::MenuButton::builder()
        .popover(&popover)
        .valign(gtk::Align::Center)
        .tooltip_text(name)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}
