use gettextrs::gettext;
use relm4::gtk;
use relm4::gtk::gio;
use relm4::gtk::prelude::*;

/// A Markdown style TDLib's parser understands (`drafts::parse_markdown`).
struct Style {
    action: &'static str,
    label: fn() -> String,
    marker: &'static str,
    accel: &'static str,
}

const STYLES: &[Style] = &[
    Style {
        action: "bold",
        label: || gettext("Bold"),
        marker: "**",
        accel: "<Control>b",
    },
    Style {
        action: "italic",
        label: || gettext("Italic"),
        marker: "__",
        accel: "<Control>i",
    },
    Style {
        action: "strikethrough",
        label: || gettext("Strikethrough"),
        marker: "~~",
        accel: "<Control><Shift>x",
    },
    Style {
        action: "monospace",
        label: || gettext("Monospace"),
        marker: "`",
        accel: "<Control><Shift>m",
    },
    Style {
        action: "spoiler",
        label: || gettext("Spoiler"),
        marker: "||",
        accel: "<Control><Shift>p",
    },
];

/// Adds the formatting shortcuts and the "Formatting" context menu to the composer's text.
pub fn install(view: &gtk::TextView) {
    let actions = gio::SimpleActionGroup::new();
    let shortcuts = gtk::ShortcutController::new();
    let styles = gio::Menu::new();

    for style in STYLES {
        let action = gio::SimpleAction::new(style.action, None);
        let buffer = view.buffer();
        action.connect_activate(move |_, _| toggle(&buffer, style.marker));
        actions.add_action(&action);

        let name = format!("format.{}", style.action);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(style.accel),
            Some(gtk::NamedAction::new(&name)),
        ));
        let item = gio::MenuItem::new(Some(&(style.label)()), Some(&name));
        item.set_attribute_value("accel", Some(&style.accel.to_variant()));
        styles.append_item(&item);
    }

    view.insert_action_group("format", Some(&actions));
    view.add_controller(shortcuts);
    let menu = gio::Menu::new();
    menu.append_submenu(Some(&gettext("Formatting")), &styles);
    view.set_extra_menu(Some(&menu));
}

/// Title and accelerator of each style, for the shortcuts dialog.
pub fn shortcuts() -> impl Iterator<Item = (String, &'static str)> {
    STYLES.iter().map(|style| ((style.label)(), style.accel))
}

/// Puts `marker` around the selection, or takes it away if it is there. Without a selection
/// the cursor ends up between the two markers.
fn toggle(buffer: &gtk::TextBuffer, marker: &str) {
    let (start, end) = selection(buffer);
    // Markers are ASCII, so bytes count characters.
    let width = marker.len() as i32;
    let is_marker = |from: i32| {
        let (from, to) = (
            buffer.iter_at_offset(from),
            buffer.iter_at_offset(from + width),
        );
        buffer.text(&from, &to, true) == marker
    };
    let is_wrapped = start >= width && is_marker(start - width) && is_marker(end);

    buffer.begin_user_action();
    // The end goes first: a change there leaves the start's offset valid.
    let shift = if is_wrapped {
        for from in [end, start - width] {
            let mut to = buffer.iter_at_offset(from + width);
            buffer.delete(&mut buffer.iter_at_offset(from), &mut to);
        }
        -width
    } else {
        for at in [end, start] {
            buffer.insert(&mut buffer.iter_at_offset(at), marker);
        }
        width
    };
    buffer.end_user_action();

    buffer.select_range(
        &buffer.iter_at_offset(start + shift),
        &buffer.iter_at_offset(end + shift),
    );
}

/// Offsets of the selection without the spaces around it, or of the cursor twice. A double
/// click may take the space after a word, and a marker belongs next to the word.
fn selection(buffer: &gtk::TextBuffer) -> (i32, i32) {
    let Some((start, end)) = buffer.selection_bounds() else {
        let cursor = buffer.cursor_position();
        return (cursor, cursor);
    };

    let text = buffer.text(&start, &end, true);
    let leading = text.chars().take_while(|c| c.is_whitespace()).count() as i32;
    let trimmed = text.trim().chars().count() as i32;
    if trimmed == 0 {
        return (start.offset(), end.offset());
    }
    let start = start.offset() + leading;
    (start, start + trimmed)
}
