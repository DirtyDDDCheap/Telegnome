//! The card with the sound that plays, under the header of every page.

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;

use super::{Change, Status, playlist};
use crate::components::sound_controls::{Speed, Volume};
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

    let speed = Speed::new(super::rate, super::set_rate);
    let volume = Volume::new(
        gtk::Orientation::Horizontal,
        gtk::PositionType::Bottom,
        super::set_volume,
    );
    let list = playlist::button();
    let close = icon_button("ggram-close-symbolic", &gettext("Close"));
    close.connect_clicked(|_| super::stop());

    let row = gtk::Box::builder().css_classes(["player-row"]).build();
    for button in [&previous, &play, &next] {
        row.append(button);
    }
    row.append(&track);
    row.append(&speed.button);
    row.append(&volume.root);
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
    narrow.add_setter(&speed.button, "visible", Some(&false.to_value()));
    narrow.add_setter(&volume.root, "visible", Some(&false.to_value()));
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
            speed.show(super::rate());
            volume.show(super::volume());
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
