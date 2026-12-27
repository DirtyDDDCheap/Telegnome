//! What a bot answers to the text in the message box: pictures side by side, or a list, over
//! the message box, which keeps the keyboard focus.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::adw;
use relm4::gtk::{self, gdk, glib, pango, prelude::*};
use tdlib_rs::enums::InlineQueryResultsButtonType;

use crate::components::sticker_view::StickerView;
use crate::components::thumbnail::Thumbnail;
use crate::features::bot::inline_query::{Found, Look, Page};
use crate::features::media::Media;

const MAX_HEIGHT: i32 = 320;
const PICTURE_HEIGHT: i32 = 96;
const PICTURE_WIDTHS: std::ops::RangeInclusive<i32> = 64..=220;
const THUMBNAIL: i32 = 44;
const PICTURE_SPACING: i32 = 4;
/// Between the message box's width and that of the results.
const FRAME: i32 = 12;

#[derive(Debug)]
pub enum Event {
    /// The id of a result.
    Pick(String),
    NextPage,
    /// Starts the bot in its own chat with this parameter.
    Start(String),
}

type OnEvent = Rc<dyn Fn(Event)>;

pub struct InlineResults {
    popover: gtk::Popover,
    pictures: adw::WrapBox,
    lines: gtk::ListBox,
    button: gtk::Button,
    ids: Rc<RefCell<Vec<String>>>,
    parameter: Rc<RefCell<String>>,
    has_next: Rc<Cell<bool>>,
    views: RefCell<Vec<StickerView>>,
    /// How much of its line the last picture leaves taken.
    line_width: Cell<i32>,
    /// The picture that the arrow keys are on.
    marked: Rc<Cell<Option<i32>>>,
    on_event: OnEvent,
}

impl InlineResults {
    pub fn new(
        field: &impl IsA<gtk::Widget>,
        view: &gtk::TextView,
        on_event: impl Fn(Event) + 'static,
    ) -> Self {
        let on_event: OnEvent = Rc::new(on_event);
        let pictures = adw::WrapBox::builder()
            .child_spacing(PICTURE_SPACING)
            .line_spacing(PICTURE_SPACING)
            .justify(adw::JustifyMode::None)
            .build();
        let lines = gtk::ListBox::builder()
            .css_classes(["suggestions"])
            .selection_mode(gtk::SelectionMode::Browse)
            .can_focus(false)
            .build();
        let button = gtk::Button::builder()
            .css_classes(["flat"])
            .can_focus(false)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.append(&button);
        content.append(&pictures);
        content.append(&lines);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_HEIGHT)
            .build();
        let popover = gtk::Popover::builder()
            .child(&scroller)
            .css_classes(["suggestions-popover"])
            .autohide(false)
            .can_focus(false)
            .has_arrow(false)
            .position(gtk::PositionType::Top)
            .build();
        popover.set_parent(field);
        popover.set_offset(0, -6);

        let this = Self {
            popover,
            pictures,
            lines,
            button,
            ids: Rc::default(),
            parameter: Rc::default(),
            has_next: Rc::default(),
            views: RefCell::default(),
            line_width: Cell::default(),
            marked: Rc::default(),
            on_event,
        };
        let (has_next, emit) = (this.has_next.clone(), this.on_event.clone());
        scroller.vadjustment().connect_value_changed(move |place| {
            let is_near_end = place.value() + 2.0 * place.page_size() > place.upper();
            if is_near_end && has_next.replace(false) {
                emit(Event::NextPage);
            }
        });
        let (ids, emit) = (this.ids.clone(), this.on_event.clone());
        this.lines.connect_row_activated(move |_, row| {
            let id = ids.borrow().get(row.index() as usize).cloned();
            if let Some(id) = id {
                emit(Event::Pick(id));
            }
        });
        let (parameter, emit) = (this.parameter.clone(), this.on_event.clone());
        this.button
            .connect_clicked(move |_| emit(Event::Start(parameter.borrow().clone())));
        this.install_keys(view);
        this
    }

    fn install_keys(&self, view: &gtk::TextView) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (open, lines) = (self.popover.clone(), self.lines.clone());
        let (pictures, marked) = (self.pictures.clone(), self.marked.clone());
        let (ids, emit) = (self.ids.clone(), self.on_event.clone());
        keys.connect_key_pressed(move |_, key, _, state| {
            let modifiers = state & gtk::accelerator_get_default_mod_mask();
            if !open.is_visible() || !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            if key == gdk::Key::Escape {
                open.popdown();
                return glib::Propagation::Stop;
            }
            let pick = |index: i32| {
                let id = ids.borrow().get(index as usize).cloned();
                if let Some(id) = id {
                    emit(Event::Pick(id));
                }
            };
            if pictures.is_visible() {
                let place = marked.get();
                match (key, place) {
                    (gdk::Key::Return | gdk::Key::KP_Enter, Some(index)) => pick(index),
                    (gdk::Key::Down | gdk::Key::KP_Down, None) => mark(&pictures, &marked, 0),
                    (gdk::Key::Down | gdk::Key::KP_Down | gdk::Key::Right, Some(index)) => {
                        mark(&pictures, &marked, index + 1);
                    }
                    (gdk::Key::Up | gdk::Key::KP_Up | gdk::Key::Left, Some(index)) => {
                        mark(&pictures, &marked, index - 1);
                    }
                    _ => return glib::Propagation::Proceed,
                }
                return glib::Propagation::Stop;
            }
            if !lines.is_visible() {
                return glib::Propagation::Proceed;
            }
            let index = lines.selected_row().map_or(0, |row| row.index());
            match key {
                gdk::Key::Up | gdk::Key::KP_Up => super::suggestions::select(&lines, index - 1),
                gdk::Key::Down | gdk::Key::KP_Down => {
                    super::suggestions::select(&lines, index + 1);
                }
                gdk::Key::Return | gdk::Key::KP_Enter => pick(index),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        view.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let open = self.popover.clone();
        focus.connect_leave(move |_| open.popdown());
        view.add_controller(focus);
    }

    pub fn hide(&self) {
        self.popover.popdown();
        self.has_next.set(false);
        self.clear();
    }

    fn clear(&self) {
        for view in self.views.take() {
            view.clear();
        }
        self.pictures.remove_all();
        self.lines.remove_all();
        self.ids.borrow_mut().clear();
        self.marked.set(None);
        self.line_width.set(0);
    }

    /// The first page replaces what another question brought.
    pub fn show(&self, page: &Page, is_first: bool) {
        if is_first {
            self.clear();
            self.show_button(page);
        }
        let shows_pictures = if is_first {
            !page.found.is_empty()
                && page
                    .found
                    .iter()
                    .all(|found| matches!(found.look, Look::Picture(_)))
        } else {
            self.pictures.is_visible()
        };
        self.pictures.set_visible(shows_pictures);
        self.lines
            .set_visible(!shows_pictures && !page.found.is_empty());
        let width = self.popover.parent().map_or(0, |field| field.width()) - FRAME;
        let natural: Vec<i32> = page
            .found
            .iter()
            .map(|found| match &found.look {
                Look::Picture(media) => picture_width(media),
                Look::Line { .. } => 0,
            })
            .collect();
        let (widths, taken) = fill_lines(&natural, width, self.line_width.get());
        self.line_width.set(taken);
        for (found, width) in page.found.iter().zip(widths) {
            self.ids.borrow_mut().push(found.id.clone());
            match &found.look {
                Look::Picture(media) if shows_pictures => {
                    self.pictures.append(&self.picture(found, media, width));
                }
                look => self.lines.append(&line(look)),
            }
        }
        self.has_next.set(!page.next.is_empty());
        if is_first && page.found.is_empty() && !self.button.is_visible() {
            self.hide();
            return;
        }
        if is_first {
            super::suggestions::select(&self.lines, 0);
            if let Some(field) = self.popover.parent() {
                self.popover.set_size_request(field.width(), -1);
            }
            self.popover.popup();
        }
    }

    fn show_button(&self, page: &Page) {
        let start = page
            .button
            .as_ref()
            .and_then(|button| match &button.r#type {
                InlineQueryResultsButtonType::StartBot(start) => {
                    Some((&button.text, &start.parameter))
                }
                // Opens a mini app.
                InlineQueryResultsButtonType::WebApp(_) => None,
            });
        self.button.set_visible(start.is_some());
        if let Some((text, parameter)) = start {
            self.button.set_label(text);
            self.parameter.replace(parameter.clone());
        }
    }

    fn picture(&self, found: &Found, media: &Media, width: i32) -> gtk::Button {
        let view = StickerView::new();
        view.show(media, (width, PICTURE_HEIGHT));
        let button = gtk::Button::builder()
            .child(&view.root)
            .css_classes(["flat", "inline-picture"])
            .can_focus(false)
            .overflow(gtk::Overflow::Hidden)
            .build();
        let (id, emit) = (found.id.clone(), self.on_event.clone());
        button.connect_clicked(move |_| emit(Event::Pick(id.clone())));
        self.views.borrow_mut().push(view);
        button
    }
}

fn picture_width(media: &Media) -> i32 {
    let (width, height) = media.natural;
    let wide = width * PICTURE_HEIGHT / height.max(1);
    wide.clamp(*PICTURE_WIDTHS.start(), *PICTURE_WIDTHS.end())
}

/// Widens the pictures of each full line until it is `line` wide. The first line may already
/// hold `taken` pixels of an earlier page. Also gives what the last line takes.
fn fill_lines(natural: &[i32], line: i32, mut taken: i32) -> (Vec<i32>, i32) {
    let mut widths = Vec::with_capacity(natural.len());
    let mut start = 0;
    let mut is_continued = taken > 0;
    for (place, width) in natural.iter().enumerate() {
        let with_next = taken + if taken > 0 { PICTURE_SPACING } else { 0 } + width;
        if with_next <= line {
            taken = with_next;
            widths.push(*width);
            continue;
        }
        let count = (place - start) as i32;
        if count > 0 && !is_continued {
            let (each, rest) = ((line - taken) / count, (line - taken) % count);
            for (nth, width) in widths[start..].iter_mut().enumerate() {
                *width += each + i32::from((nth as i32) < rest);
            }
        }
        (start, taken, is_continued) = (place, *width, false);
        widths.push(*width);
    }
    (widths, taken)
}

/// Moves the mark on a picture and scrolls to it. Before the first one there is none.
fn mark(pictures: &adw::WrapBox, marked: &Cell<Option<i32>>, index: i32) {
    let all = pictures.observe_children();
    let picture = |index: i32| {
        let item = all.item(u32::try_from(index).ok()?)?;
        item.downcast::<gtk::Widget>().ok()
    };
    if index >= all.n_items() as i32 {
        return;
    }
    if let Some(old) = marked.get().and_then(picture) {
        old.remove_css_class("marked");
    }
    let new = picture(index);
    marked.set(new.as_ref().map(|_| index));
    let Some(new) = new else {
        return;
    };
    new.add_css_class("marked");
    let viewport = new.ancestor(gtk::Viewport::static_type());
    if let Some(viewport) = viewport.and_downcast::<gtk::Viewport>() {
        viewport.scroll_to(&new, None);
    }
}

/// The popover is not a child of the message box in GTK's eyes: it has to go by hand.
impl Drop for InlineResults {
    fn drop(&mut self) {
        self.clear();
        self.popover.unparent();
    }
}

fn line(look: &Look) -> gtk::ListBoxRow {
    let (title, detail, image) = match look {
        Look::Line {
            title,
            detail,
            image,
        } => (title.as_str(), detail.as_str(), image.as_ref()),
        Look::Picture(media) => (media.title.as_str(), "", media.image.as_ref()),
    };
    let content = gtk::Box::builder().spacing(10).build();
    if image.is_some() {
        let thumbnail = Thumbnail::sized(THUMBNAIL);
        thumbnail.show(image);
        content.append(&thumbnail.root);
    } else {
        let letter: String = title.chars().take(1).flat_map(char::to_uppercase).collect();
        let tile = gtk::Label::builder()
            .label(letter)
            .css_classes(["letter-tile"])
            .width_request(THUMBNAIL)
            .height_request(THUMBNAIL)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        content.append(&tile);
    }
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    for (text, class) in [(title, "heading"), (detail, "dim-label")] {
        let first_line = text.lines().next().unwrap_or_default();
        if first_line.is_empty() {
            continue;
        }
        let label = gtk::Label::builder()
            .label(first_line)
            .css_classes([class])
            .ellipsize(pango::EllipsizeMode::End)
            .xalign(0.0)
            .build();
        texts.append(&label);
    }
    content.append(&texts);
    gtk::ListBoxRow::builder()
        .child(&content)
        .can_focus(false)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_lines_reach_the_edge() {
        let (widths, taken) = fill_lines(&[100, 100, 100, 100], 310, 0);
        assert_eq!(widths, [101, 101, 100, 100]);
        assert_eq!(widths[..3].iter().sum::<i32>() + 2 * PICTURE_SPACING, 310);
        assert_eq!(taken, 100);
    }

    #[test]
    fn a_line_of_two_pages_keeps_its_widths() {
        let (widths, taken) = fill_lines(&[100, 100, 100], 310, 100);
        assert_eq!(widths, [100, 100, 100]);
        assert_eq!(taken, 100);
    }
}
