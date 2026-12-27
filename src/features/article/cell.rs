//! A small formatted text: a cell of a table or the caption of a picture.

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, gio, glib};
use tdlib_rs::enums::RichText as Rich;

use super::format;
use super::inline;
use crate::components::composer::rich_text::RichText;
use crate::components::composer::{emoji_pictures, paste};
use crate::components::widgets::ask_before_discarding;

#[derive(Clone)]
pub struct Cell {
    pub view: gtk::TextView,
    text: RichText,
}

impl Cell {
    pub fn new(text: &Rich, label: &str) -> Self {
        let shown = RichText::for_article();
        let view = gtk::TextView::builder()
            .buffer(&shown.buffer)
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(10)
            .right_margin(10)
            .css_classes(["article-cell"])
            .build();
        view.update_property(&[gtk::accessible::Property::Label(label)]);
        let cell = Self { view, text: shown };
        cell.fill(text);
        format::install_on_cell(&cell.view, &cell.text);
        emoji_pictures::install(&cell.view, &cell.text);
        paste::install_formatted(&cell.view, &cell.text);
        cell
    }

    fn fill(&self, text: &Rich) {
        self.text.is_programmatic.set(true);
        let buffer = &self.text.buffer;
        inline::append(&self.text, text, &mut |object| {
            let mut end = buffer.end_iter();
            let anchor = buffer.create_child_anchor(&mut end);
            let label = gtk::Label::builder()
                .use_markup(true)
                .label(crate::components::page::text::Text::of(object).markup)
                .build();
            self.view.add_child_at_anchor(&label, &anchor);
            let object = glib::BoxedAnyObject::new(object.clone());
            // SAFETY: only `object_of` reads this key, as the same type.
            unsafe { anchor.set_data(OBJECT, object) };
        });
        self.text.is_programmatic.set(false);
        buffer.place_cursor(&buffer.start_iter());
    }

    pub fn text(&self) -> Rich {
        let (start, end) = self.text.buffer.bounds();
        inline::read(&self.text, &start, &end, &object_of)
    }
}

const OBJECT: &str = "article-object";

fn object_of(anchor: &gtk::TextChildAnchor) -> Option<Rich> {
    // SAFETY: only `Cell::fill` sets this key, to this type.
    let object = unsafe { anchor.data::<glib::BoxedAnyObject>(OBJECT)?.as_ref() };
    Some(object.borrow::<Rich>().clone())
}

/// A dialog with a cancel and an apply button around `content`. The caller adds what to ask
/// before closing it.
pub fn apply_dialog(
    title: &str,
    content: &impl IsA<gtk::Widget>,
    width: i32,
    on_apply: impl Fn() + 'static,
) -> (adw::Dialog, gtk::Button) {
    let apply = gtk::Button::builder()
        .label(gettext("Apply"))
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&apply);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(width)
        .child(&view)
        .build();
    let weak = dialog.downgrade();
    apply.connect_clicked(move |_| {
        on_apply();
        if let Some(dialog) = weak.upgrade() {
            dialog.force_close();
        }
    });

    let weak = apply.downgrade();
    let shortcut = gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>Return|<Control>KP_Enter"),
        Some(gtk::CallbackAction::new(move |_, _| {
            if let Some(apply) = weak.upgrade().filter(|apply| apply.is_sensitive()) {
                apply.emit_clicked();
            }
            glib::Propagation::Stop
        })),
    );
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
    shortcuts.add_shortcut(shortcut);
    dialog.add_controller(shortcuts);
    (dialog, apply)
}

/// Asks for the text under a picture or file. Enter takes it.
pub fn edit_caption(
    parent: &impl IsA<gtk::Widget>,
    caption: &Rich,
    on_apply: impl Fn(Rich) + 'static,
) {
    let cell = Cell::new(caption, &gettext("Caption"));
    let frame = gtk::Frame::builder()
        .child(&cell.view)
        .margin_top(6)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    let edited = cell.clone();
    let (dialog, apply) = apply_dialog(&gettext("Caption"), &frame, 400, move || {
        on_apply(edited.text());
    });
    let keys = gtk::EventControllerKey::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    keys.connect_key_pressed(move |_, key, _, state| {
        let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
        if !is_enter || state.contains(gdk::ModifierType::SHIFT_MASK) {
            return glib::Propagation::Proceed;
        }
        apply.emit_clicked();
        glib::Propagation::Stop
    });
    cell.view.add_controller(keys);
    let (first, cell) = (cell.text(), cell);
    dialog.set_focus(Some(&cell.view));
    ask_before_discarding(&dialog, move || cell.text() != first);
    dialog.present(Some(parent));
}

/// Adds the actions of a menu; `run` gets the name of the chosen one.
pub fn add_actions(
    widget: &impl IsA<gtk::Widget>,
    group: &str,
    names: &[&'static str],
    run: impl Fn(&'static str) + Clone + 'static,
) {
    let actions = gio::SimpleActionGroup::new();
    for &name in names {
        let action = gio::SimpleAction::new(name, None);
        let run = run.clone();
        action.connect_activate(move |_, _| run(name));
        actions.add_action(&action);
    }
    widget.insert_action_group(group, Some(&actions));
}
