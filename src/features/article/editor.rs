//! The article's text view. What a line is (a heading, an item of a list, code) is a tag on it
//! and on the "\n" that ends it, so an empty line can be something too. For that the last line
//! of the buffer is always an extra empty one.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, glib, pango};
use tdlib_rs::enums::{PageBlock, RichText as Rich};

use super::canvas::{Canvas, Run, Shape};
use super::document::{self, Kind, Line, MAX_LEVEL, Mark, SOFT_BREAK};
use super::inline;
use super::markers::{self, Marker, Markers};
use crate::components::composer::rich_text::RichText;
use crate::components::composer::{emoji_pictures, format, keep_cursor, paste};
use crate::components::custom_emoji::{EmojiLabel, SIDE};
use crate::components::page::text::Text;
use crate::components::page::{Builder, Shown};
use crate::libs::fonts;

const MARGIN: i32 = 20;
/// Typing without a longer pause is undone in one step.
const UNDO_PAUSE: Duration = Duration::from_millis(700);
const UNDO_MAX: usize = 200;

#[derive(Clone)]
#[expect(clippy::large_enum_variant, reason = "there are never many")]
pub enum Object {
    /// Alone in its line.
    Block(PageBlock),
    /// Between the words of a line.
    Inline(Rich),
}

struct Placed {
    anchor: gtk::TextChildAnchor,
    object: Object,
    widget: gtk::Widget,
    shown: Shown,
}

type State = (Vec<Line>, i32);

#[derive(Default)]
struct History {
    undo: Vec<State>,
    redo: Vec<State>,
    current: State,
    /// When the last step got its last change; `None` ends the step.
    changed: Option<Instant>,
}

type OnObject = Box<dyn Fn(&gtk::Widget, &gtk::TextChildAnchor)>;

pub struct Editor {
    pub root: gtk::Overlay,
    pub view: Canvas,
    pub text: RichText,
    this: Weak<Self>,
    placeholder: gtk::Label,
    /// For the formulas inside of a line.
    lowered: gtk::TextTag,
    kinds: RefCell<Vec<(Kind, gtk::TextTag)>>,
    objects: RefCell<Vec<Placed>>,
    markers: Markers,
    history: RefCell<History>,
    /// The editor itself changes the text.
    is_busy: Cell<bool>,
    is_waiting: Cell<bool>,
    /// What the first of two lines was that a deletion joins.
    joined: RefCell<Option<Kind>>,
    on_object: RefCell<Option<OnObject>>,
}

impl Editor {
    pub fn new() -> Rc<Self> {
        let text = RichText::for_article();
        // GTK's own undo knows no formatting.
        text.buffer.set_enable_undo(false);
        let view = Canvas::new();
        view.set_buffer(Some(&text.buffer));
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_top_margin(12);
        view.set_bottom_margin(24);
        view.set_left_margin(MARGIN);
        view.set_right_margin(MARGIN);
        view.add_css_class("article-text");
        view.update_property(&[gtk::accessible::Property::Label(&gettext("Article"))]);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build();
        let placeholder = gtk::Label::builder()
            .label(gettext("Type something…"))
            .css_classes(["dim-label", "article-text"])
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(MARGIN)
            .margin_top(12 + BODY_GAP)
            .can_target(false)
            .build();
        let root = gtk::Overlay::builder().child(&scroller).build();
        root.add_overlay(&placeholder);

        let lowered = gtk::TextTag::builder().rise(-5 * pango::SCALE).build();
        text.buffer.tag_table().add(&lowered);
        let editor = Rc::new_cyclic(|this| Self {
            root,
            view,
            text,
            this: this.clone(),
            placeholder,
            lowered,
            kinds: RefCell::default(),
            objects: RefCell::default(),
            markers: Markers::default(),
            history: RefCell::default(),
            is_busy: Cell::default(),
            is_waiting: Cell::default(),
            joined: RefCell::default(),
            on_object: RefCell::default(),
        });
        let view = editor.view.upcast_ref();
        emoji_pictures::install(view, &editor.text);
        paste::install_formatted(view, &editor.text);
        keep_cursor::install(view);
        editor.watch();
        editor.load(&[]);
        editor.history.replace(History::default());
        editor
    }

    /// A click on a picture, table or formula.
    pub fn connect_object(&self, run: impl Fn(&gtk::Widget, &gtk::TextChildAnchor) + 'static) {
        self.on_object.replace(Some(Box::new(run)));
    }

    fn buffer(&self) -> &gtk::TextBuffer {
        &self.text.buffer
    }

    fn watch(&self) {
        let this = self.this.clone();
        self.buffer().connect_delete_range(move |_, start, end| {
            if let Some(this) = this.upgrade()
                && !this.is_busy.get()
                && start.line() != end.line()
            {
                let first = if start.offset() < end.offset() {
                    start
                } else {
                    end
                };
                // An empty line leaves nothing behind.
                let kind = (!first.starts_line()).then(|| this.kind(first.line()));
                this.joined.replace(kind);
            }
        });
        let this = self.this.clone();
        self.buffer()
            .connect_local("insert-text", true, move |args| {
                let this = this.upgrade().filter(|this| !this.is_busy.get())?;
                let end = args[1].get::<gtk::TextIter>().ok()?;
                let text = args[2].get::<&str>().ok()?;
                // `settle` finds what pasted lines are.
                if text.contains('\n') {
                    let mut start = end;
                    start.backward_chars(text.chars().count() as i32);
                    for (_, tag) in this.kinds.borrow().iter() {
                        this.buffer().remove_tag(tag, &start, &end);
                    }
                }
                None
            });
        let this = self.this.clone();
        self.buffer().connect_end_user_action(move |_| {
            if let Some(this) = this.upgrade() {
                this.settle();
            }
        });
        let this = self.this.clone();
        let later = move || {
            if let Some(this) = this.upgrade() {
                this.record_later();
            }
        };
        let (on_apply, on_remove) = (later.clone(), later.clone());
        self.buffer().connect_changed(move |_| later());
        self.buffer()
            .connect_apply_tag(move |_, _, _, _| on_apply());
        self.buffer()
            .connect_remove_tag(move |_, _, _, _| on_remove());

        let this = self.this.clone();
        if let Some(adjustment) = self.view.hadjustment() {
            adjustment.connect_page_size_notify(move |_| {
                if let Some(this) = this.upgrade() {
                    this.fit_later();
                }
            });
        }
        let this = self.this.clone();
        self.markers.connect_check(move |line| {
            if let Some(this) = this.upgrade()
                && let Kind::Item {
                    mark: Mark::Check(is_checked),
                    level,
                } = this.kind(line)
            {
                let mark = Mark::Check(!is_checked);
                this.end_step();
                this.set_kind(line, line, &Kind::Item { mark, level });
            }
        });
    }

    /// Runs changes of the editor's own.
    fn busy<T>(&self, change: impl FnOnce() -> T) -> T {
        let was_busy = self.is_busy.replace(true);
        let was_programmatic = self.text.is_programmatic.replace(true);
        let result = change();
        self.text.is_programmatic.set(was_programmatic);
        self.is_busy.set(was_busy);
        result
    }

    // ---- Lines ----

    fn last_line(&self) -> i32 {
        self.buffer().line_count() - 1
    }

    fn line_start(&self, line: i32) -> gtk::TextIter {
        let buffer = self.buffer();
        buffer.iter_at_line(line).unwrap_or(buffer.end_iter())
    }

    /// Before the line's "\n".
    fn line_end(&self, line: i32) -> gtk::TextIter {
        let mut end = self.line_start(line);
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        end
    }

    fn tagged_kind(&self, line: i32) -> Option<Kind> {
        let end = self.line_end(line);
        let kinds = self.kinds.borrow();
        let tagged = kinds.iter().find(|(_, tag)| end.has_tag(tag));
        tagged.map(|(kind, _)| kind.clone())
    }

    pub fn kind(&self, line: i32) -> Kind {
        self.tagged_kind(line).unwrap_or(Kind::Body)
    }

    pub fn cursor_line(&self) -> i32 {
        let cursor = self.buffer().cursor_position();
        self.buffer().iter_at_offset(cursor).line()
    }

    /// The first and last line of the selection.
    pub fn selected_lines(&self) -> (i32, i32) {
        match self.buffer().selection_bounds() {
            Some((start, end)) => {
                // Up to the start of a line is without it.
                let is_over = end.starts_line() && end.line() > start.line();
                (start.line(), end.line() - i32::from(is_over))
            }
            None => (self.cursor_line(), self.cursor_line()),
        }
    }

    fn kind_tag(&self, kind: &Kind) -> gtk::TextTag {
        let known = self.kinds.borrow();
        if let Some((_, tag)) = known.iter().find(|(other, _)| other == kind) {
            return tag.clone();
        }
        drop(known);
        let tag = kind_tag(kind);
        self.buffer().tag_table().add(&tag);
        // The formatting inside the line goes over it.
        tag.set_priority(0);
        self.kinds.borrow_mut().push((kind.clone(), tag.clone()));
        tag
    }

    fn tag_line(&self, line: i32, kind: &Kind) {
        let own = self.kind_tag(kind);
        let start = self.line_start(line);
        let mut end = self.line_end(line);
        end.forward_char();
        for (_, tag) in self.kinds.borrow().iter() {
            let mut toggle = start;
            let is_even = !toggle.forward_to_tag_toggle(Some(tag)) || toggle >= end;
            let has = start.has_tag(tag);
            if *tag == own {
                if !(has && is_even) {
                    self.buffer().apply_tag(tag, &start, &end);
                }
            } else if has || !is_even {
                self.buffer().remove_tag(tag, &start, &end);
            }
        }
    }

    pub fn set_kind(&self, first: i32, last: i32, kind: &Kind) {
        self.busy(|| {
            self.add_last_line_after(last);
            for line in first..=last {
                if self.block_at(line).is_none() {
                    self.tag_line(line, kind);
                }
            }
        });
        self.settle();
    }

    /// Makes the selected lines this, or plain text again when they are it already.
    pub fn toggle_kind(&self, kind: &Kind) {
        let (first, last) = self.selected_lines();
        let is_it = (first..=last).all(|line| is_like(&self.kind(line), kind));
        self.end_step();
        if is_it {
            return self.set_kind(first, last, &Kind::Body);
        }
        self.busy(|| self.add_last_line_after(last));
        for line in first..=last {
            // The place in a list stays when only its marks change.
            let kind = match (kind, self.kind(line)) {
                (Kind::Item { mark, .. }, Kind::Item { level, .. }) => {
                    Kind::Item { mark: *mark, level }
                }
                _ => kind.clone(),
            };
            self.set_kind(line, line, &kind);
        }
    }

    pub fn indent(&self, by: i32) {
        let (first, last) = self.selected_lines();
        self.end_step();
        for line in first..=last {
            if let Kind::Item { mark, level } = self.kind(line) {
                let level = (level + by).clamp(0, MAX_LEVEL);
                self.set_kind(line, line, &Kind::Item { mark, level });
            }
        }
    }

    fn add_last_line_after(&self, line: i32) {
        if line >= self.last_line() {
            self.insert_keeping_cursor(self.buffer().char_count(), "\n");
        }
    }

    /// GTK moves a cursor that is at this place behind the new text.
    fn insert_keeping_cursor(&self, offset: i32, text: &str) {
        let buffer = self.buffer();
        let is_at_cursor = buffer.cursor_position() == offset && !buffer.has_selection();
        buffer.insert(&mut buffer.iter_at_offset(offset), text);
        if is_at_cursor {
            buffer.place_cursor(&buffer.iter_at_offset(offset));
        }
    }

    /// Brings the lines in order after a change.
    fn settle(&self) {
        if self.is_busy.get() {
            return;
        }
        self.busy(|| {
            let (gone, kept) = self
                .objects
                .take()
                .into_iter()
                .partition::<Vec<_>, _>(|placed| placed.anchor.is_deleted());
            self.objects.replace(kept);
            gone.iter().for_each(|placed| placed.shown.clear());

            if let Some(kind) = self.joined.take() {
                self.tag_line(self.cursor_line(), &kind);
            }
            if !self.line_start(self.last_line()).ends_line() {
                self.add_last_line_after(self.last_line());
            }
            self.free_blocks();
            self.tag_new_lines();
        });
        self.record_later();
    }

    /// A picture or table is alone in its line.
    fn free_blocks(&self) {
        let anchors: Vec<_> = self
            .objects
            .borrow()
            .iter()
            .filter(|placed| matches!(placed.object, Object::Block(_)))
            .map(|placed| placed.anchor.clone())
            .collect();
        for anchor in anchors {
            let mut place = self.buffer().iter_at_child_anchor(&anchor);
            let kind = self.kind(place.line());
            let line = place.line();
            if !place.starts_line() {
                self.insert_keeping_cursor(place.offset(), "\n");
                self.tag_line(line, &kind);
                place = self.buffer().iter_at_child_anchor(&anchor);
            }
            place.forward_char();
            if !place.ends_line() {
                let line = place.line();
                self.buffer().insert(&mut place, "\n");
                self.tag_line(line + 1, &kind);
            }
            let line = self.buffer().iter_at_child_anchor(&anchor).line();
            self.tag_line(line, &Kind::Body);
        }
    }

    /// Pasted lines are what the line was that they went into, unless they brought their own.
    fn tag_new_lines(&self) {
        let mut below = Kind::Body;
        for line in (0..self.last_line()).rev() {
            let kind = match self.tagged_kind(line) {
                Some(kind) => {
                    below = kind.clone();
                    kind
                }
                None => below.clone(),
            };
            self.tag_line(line, &kind);
        }
    }

    // ---- Keys ----

    /// Returns whether Enter did something else than a plain new line.
    pub fn enter(&self) -> bool {
        let line = self.cursor_line();
        let kind = self.kind(line);
        if self.buffer().has_selection() || kind == Kind::Body {
            if let Some(language) = self.typed_fence(line) {
                self.end_step();
                self.clear_line(line);
                self.set_kind(line, line, &Kind::Code { language });
                return true;
            }
            return false;
        }

        let (start, end) = (self.line_start(line), self.line_end(line));
        let cursor = self.buffer().cursor_position();
        if start.offset() == end.offset() {
            // An empty line ends what it is in.
            let next = match kind {
                Kind::Item { mark, level } if level > 0 => Kind::Item {
                    mark,
                    level: level - 1,
                },
                _ => Kind::Body,
            };
            self.end_step();
            self.set_kind(line, line, &next);
            return true;
        }

        let (above, below) = match &kind {
            Kind::Heading(_) | Kind::Footer | Kind::PullQuote if cursor == end.offset() => {
                (kind.clone(), Kind::Body)
            }
            Kind::Heading(_) if cursor == start.offset() => (Kind::Body, kind.clone()),
            Kind::Item {
                mark: Mark::Check(_),
                level,
            } => {
                let next = Kind::Item {
                    mark: Mark::Check(false),
                    level: *level,
                };
                (kind.clone(), next)
            }
            _ => (kind.clone(), kind.clone()),
        };
        self.busy(|| {
            self.buffer().insert_at_cursor("\n");
            self.tag_line(line, &above);
            self.tag_line(line + 1, &below);
        });
        self.settle();
        self.view.scroll_mark_onscreen(&self.buffer().get_insert());
        true
    }

    /// A line break that doesn't end the paragraph.
    pub fn soft_break(&self) {
        let is_code = matches!(self.kind(self.cursor_line()), Kind::Code { .. });
        let text = if is_code { '\n' } else { SOFT_BREAK };
        self.buffer().begin_user_action();
        self.buffer().delete_selection(true, true);
        self.buffer().insert_at_cursor(&text.to_string());
        self.buffer().end_user_action();
    }

    /// Returns whether Backspace did something else than deleting a character.
    pub fn backspace(&self) -> bool {
        let cursor = self.buffer().cursor_position();
        let place = self.buffer().iter_at_offset(cursor);
        if self.buffer().has_selection() || !place.starts_line() {
            return false;
        }
        let line = place.line();
        let next = match self.kind(line) {
            Kind::Body => {
                let above = (line > 0).then(|| self.block_at(line - 1)).flatten();
                let Some(anchor) = above else { return false };
                self.remove_object(&anchor);
                return true;
            }
            Kind::Item { mark, level } if level > 0 => Kind::Item {
                mark,
                level: level - 1,
            },
            _ => Kind::Body,
        };
        self.end_step();
        self.set_kind(line, line, &next);
        true
    }

    /// The marks people type for lists, headings and quotes. Returns whether this was one.
    pub fn space(&self) -> bool {
        let cursor = self.buffer().cursor_position();
        let place = self.buffer().iter_at_offset(cursor);
        let line = place.line();
        if self.buffer().has_selection() || self.kind(line) != Kind::Body {
            return false;
        }
        let typed = self.buffer().text(&self.line_start(line), &place, true);
        let item = |mark| Some(Kind::Item { mark, level: 0 });
        let kind = match typed.as_str() {
            "-" | "*" | "•" => item(Mark::Bullet),
            "1." | "1)" => item(Mark::Number),
            "[]" | "[ ]" => item(Mark::Check(false)),
            "[x]" => item(Mark::Check(true)),
            ">" => Some(Kind::Quote { is_folded: false }),
            _ => {
                let size = typed.len() as i32;
                let is_heading = (1..=6).contains(&size) && typed.chars().all(|c| c == '#');
                is_heading.then_some(Kind::Heading(size))
            }
        };
        let Some(kind) = kind else { return false };
        self.end_step();
        let length = typed.chars().count() as i32;
        self.busy(|| {
            let buffer = self.buffer();
            let mut start = buffer.iter_at_offset(cursor - length);
            buffer.delete(&mut start, &mut buffer.iter_at_offset(cursor));
        });
        self.set_kind(line, line, &kind);
        true
    }

    /// Three backticks start a block of code, in the language after them.
    fn typed_fence(&self, line: i32) -> Option<String> {
        let (start, end) = (self.line_start(line), self.line_end(line));
        let text = self.buffer().text(&start, &end, true);
        let language = text.strip_prefix("```")?;
        let is_word = language.chars().all(|c| !c.is_whitespace() && c != '`');
        is_word.then(|| language.to_owned())
    }

    fn clear_line(&self, line: i32) {
        self.busy(|| {
            let (mut start, mut end) = (self.line_start(line), self.line_end(line));
            self.buffer().delete(&mut start, &mut end);
        });
    }

    // ---- Objects ----

    /// The picture, table or formula that the line consists of.
    fn block_at(&self, line: i32) -> Option<gtk::TextChildAnchor> {
        let anchor = self.line_start(line).child_anchor()?;
        let is_block = |object: &Object| matches!(object, Object::Block(_));
        self.object(&anchor)
            .as_ref()
            .is_some_and(is_block)
            .then_some(anchor)
    }

    pub fn object(&self, anchor: &gtk::TextChildAnchor) -> Option<Object> {
        let objects = self.objects.borrow();
        let placed = objects.iter().find(|placed| placed.anchor == *anchor)?;
        Some(placed.object.clone())
    }

    /// Below the cursor's line; above it from its start, or in it when it is empty.
    pub fn insert_block(&self, block: PageBlock) {
        self.end_step();
        self.busy(|| {
            self.buffer().delete_selection(true, true);
            let mut line = self.cursor_line();
            self.add_last_line_after(line);
            let is_empty = self.line_start(line).offset() == self.line_end(line).offset();
            if !is_empty {
                let cursor = self.buffer().cursor_position();
                let is_above = cursor == self.line_start(line).offset();
                let kind = self.kind(line);
                let place = if is_above {
                    cursor
                } else {
                    self.line_end(line).offset()
                };
                self.buffer()
                    .insert(&mut self.buffer().iter_at_offset(place), "\n");
                self.tag_line(line + i32::from(is_above), &kind);
                line += i32::from(!is_above);
            }
            self.tag_line(line, &Kind::Body);
            let mut place = self.line_start(line);
            let anchor = self.buffer().create_child_anchor(&mut place);
            self.place(anchor, Object::Block(block));
            self.buffer().place_cursor(&self.line_start(line + 1));
        });
        self.settle();
        self.fit_later();
        self.view.grab_focus();
    }

    pub fn insert_inline(&self, text: Rich) {
        self.end_step();
        self.busy(|| {
            self.buffer().delete_selection(true, true);
            let cursor = self.buffer().cursor_position();
            let mut place = self.buffer().iter_at_offset(cursor);
            let anchor = self.buffer().create_child_anchor(&mut place);
            self.place(anchor, Object::Inline(text));
        });
        self.settle();
        self.view.grab_focus();
    }

    pub fn replace_object(&self, anchor: &gtk::TextChildAnchor, object: Object) {
        self.end_step();
        let mut objects = self.objects.borrow_mut();
        if let Some(index) = objects.iter().position(|placed| placed.anchor == *anchor) {
            let old = objects.remove(index);
            drop(objects);
            old.shown.clear();
            self.view.remove(&old.widget);
            self.place(anchor.clone(), object);
        }
        self.fit_later();
        self.record_later();
    }

    pub fn remove_object(&self, anchor: &gtk::TextChildAnchor) {
        if anchor.is_deleted() {
            return;
        }
        self.end_step();
        let is_block = matches!(self.object(anchor), Some(Object::Block(_)));
        self.busy(|| {
            let mut start = self.buffer().iter_at_child_anchor(anchor);
            let mut end = start;
            // With the end of its line.
            end.forward_chars(if is_block { 2 } else { 1 });
            self.buffer().delete(&mut start, &mut end);
        });
        self.settle();
        self.view.grab_focus();
    }

    fn place(&self, anchor: gtk::TextChildAnchor, object: Object) {
        let mut shown = Shown::default();
        let content: gtk::Widget = match &object {
            Object::Block(block) => {
                let mut builder = Builder {
                    shown,
                    open: Rc::new(|_| {}),
                    on_label: Some(Rc::new(|_| {})),
                };
                let content = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .css_classes(["rich-message"])
                    .build();
                builder.fill(&content, std::slice::from_ref(block));
                shown = builder.shown;
                content.upcast()
            }
            Object::Inline(text) => {
                let text = Text::of(text);
                let label = gtk::Label::builder()
                    .use_markup(true)
                    .label(&text.markup)
                    .build();
                let pictures = EmojiLabel::new(&label, SIDE);
                pictures.bind(text.places);
                pictures.root.upcast()
            }
        };
        // Only the button around it takes clicks.
        content.set_can_target(false);
        content.set_can_focus(false);
        let class = match object {
            Object::Block(_) => "article-block",
            Object::Inline(_) => "article-inline",
        };
        let button = gtk::Button::builder()
            .child(&content)
            .css_classes(["flat", class])
            .build();
        button.set_cursor_from_name(Some("default"));
        let (this, clicked) = (self.this.clone(), anchor.clone());
        button.connect_clicked(move |button| {
            if let Some(this) = this.upgrade()
                && let Some(on_object) = &*this.on_object.borrow()
            {
                on_object(button.upcast_ref(), &clicked);
            }
        });
        self.view.add_child_at_anchor(&button, &anchor);
        if class == "article-inline" {
            // GTK stands it on the line of the text, its own space below included.
            let start = self.buffer().iter_at_child_anchor(&anchor);
            let mut end = start;
            end.forward_char();
            self.buffer().apply_tag(&self.lowered, &start, &end);
        }
        self.objects.borrow_mut().push(Placed {
            anchor,
            object,
            widget: button.upcast(),
            shown,
        });
    }

    /// The text view gives a widget its smallest width.
    fn fit_blocks(&self) {
        let width = self.view.width() - 2 * MARGIN;
        if width <= 0 {
            return;
        }
        for placed in self.objects.borrow().iter() {
            if matches!(placed.object, Object::Block(_)) {
                placed.widget.set_width_request(-1);
                let (min, natural, ..) = placed.widget.measure(gtk::Orientation::Horizontal, -1);
                let fitting = natural.min(width).max(min);
                placed.widget.set_width_request(fitting);
            }
        }
    }

    fn fit_later(&self) {
        let this = self.this.clone();
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.fit_blocks();
                this.show_markers_later();
            }
        });
    }

    fn show_markers_later(&self) {
        let this = self.this.clone();
        let is_laid_out = Cell::new(false);
        self.view.add_tick_callback(move |_, _| {
            if !is_laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            if let Some(this) = this.upgrade() {
                this.show_markers();
            }
            glib::ControlFlow::Break
        });
    }

    fn show_markers(&self) {
        let kinds: Vec<_> = (0..self.last_line()).map(|line| self.kind(line)).collect();
        let numbers = document::numbers(kinds.iter().map(Some));
        let lines = (0..).zip(kinds.iter().zip(numbers));
        let markers: Vec<_> = lines
            .filter_map(|(line, (kind, number))| match kind {
                Kind::Item { mark, level } => Some(Marker {
                    line,
                    mark: *mark,
                    number,
                    left: item_margin(*level),
                }),
                _ => None,
            })
            .collect();
        self.markers.show(self.view.upcast_ref(), &markers);
        self.view.set_runs(runs(&kinds));
    }

    // ---- The whole text ----

    pub fn load(&self, lines: &[Line]) {
        self.busy(|| {
            self.objects
                .take()
                .iter()
                .for_each(|placed| placed.shown.clear());
            self.text.clear();
            for line in lines {
                let first = self.last_line();
                match line {
                    Line::Object(block) => {
                        let mut end = self.buffer().end_iter();
                        let anchor = self.buffer().create_child_anchor(&mut end);
                        self.place(anchor, Object::Block(block.clone()));
                    }
                    Line::Text(_, text) => {
                        inline::append(&self.text, text, &mut |object| {
                            let mut end = self.buffer().end_iter();
                            let anchor = self.buffer().create_child_anchor(&mut end);
                            self.place(anchor, Object::Inline(object.clone()));
                        });
                    }
                }
                let has_lines = matches!(line, Line::Text(Kind::Code { .. } | Kind::PullQuote, _));
                if !has_lines {
                    self.soften_breaks(first);
                }
                self.buffer().insert(&mut self.buffer().end_iter(), "\n");
                let kind = match line {
                    Line::Text(kind, _) => kind,
                    Line::Object(_) => &Kind::Body,
                };
                for line in first..self.last_line() {
                    self.tag_line(line, kind);
                }
            }
            self.buffer().place_cursor(&self.buffer().start_iter());
        });
        self.settle();
        self.fit_later();
    }

    /// The breaks since the line stay inside of one paragraph.
    fn soften_breaks(&self, first: i32) {
        while self.last_line() > first {
            let mut place = self.line_end(first);
            let styles = self.text.styles_at(&place);
            let offset = place.offset();
            let mut end = place;
            end.forward_char();
            self.buffer().delete(&mut place, &mut end);
            self.buffer().insert(&mut place, &SOFT_BREAK.to_string());
            for style in styles {
                self.text.apply(&style, offset, offset + 1);
            }
        }
    }

    pub fn lines(&self) -> Vec<Line> {
        let object_at = |anchor: &gtk::TextChildAnchor| match self.object(anchor)? {
            Object::Inline(text) => Some(text),
            Object::Block(_) => None,
        };
        let line = |line| {
            let anchor = self.block_at(line);
            if let Some(Object::Block(block)) = anchor.and_then(|anchor| self.object(&anchor)) {
                return Line::Object(block);
            }
            let (start, end) = (self.line_start(line), self.line_end(line));
            let text = inline::read(&self.text, &start, &end, &object_at);
            Line::Text(self.kind(line), text)
        };
        (0..self.last_line()).map(line).collect()
    }

    pub fn blocks(&self) -> Vec<PageBlock> {
        document::blocks_of(&self.lines())
    }

    // ---- Undo ----

    /// The next change can be undone by itself.
    pub fn end_step(&self) {
        self.record();
        self.history.borrow_mut().changed = None;
    }

    fn record_later(&self) {
        if self.is_waiting.replace(true) {
            return;
        }
        let this = self.this.clone();
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.is_waiting.set(false);
                this.record();
                this.show_markers_later();
            }
        });
    }

    fn record(&self) {
        if self.is_busy.get() {
            return;
        }
        let state = (self.lines(), self.buffer().cursor_position());
        let is_empty = self.buffer().char_count() == 0
            || (self.buffer().char_count() == 1 && self.kind(0) == Kind::Body);
        self.placeholder.set_visible(is_empty);

        let mut history = self.history.borrow_mut();
        if state.0 == history.current.0 {
            history.current.1 = state.1;
            return;
        }
        let now = Instant::now();
        let goes_on = history
            .changed
            .is_some_and(|last| now.duration_since(last) < UNDO_PAUSE);
        let before = std::mem::replace(&mut history.current, state);
        if !goes_on {
            history.undo.push(before);
            if history.undo.len() > UNDO_MAX {
                history.undo.remove(0);
            }
        }
        history.redo.clear();
        history.changed = Some(now);
    }

    pub fn undo(&self) {
        self.step_back(true);
    }

    pub fn redo(&self) {
        self.step_back(false);
    }

    fn step_back(&self, is_undo: bool) {
        self.end_step();
        let mut history = self.history.borrow_mut();
        let next = if is_undo {
            history.undo.pop()
        } else {
            history.redo.pop()
        };
        let Some((lines, cursor)) = next else {
            drop(history);
            return self.view.error_bell();
        };
        let left = std::mem::replace(&mut history.current, (lines.clone(), cursor));
        if is_undo {
            history.redo.push(left);
        } else {
            history.undo.push(left);
        }
        drop(history);
        self.load(&lines);
        let buffer = self.buffer();
        buffer.place_cursor(&buffer.iter_at_offset(cursor));
        self.view.scroll_mark_onscreen(&buffer.get_insert());
    }

    /// What was there first isn't a change.
    pub fn start_with(&self, lines: &[Line]) {
        self.load(lines);
        self.history.replace(History {
            current: (self.lines(), 0),
            ..History::default()
        });
        self.record();
    }

    pub fn is_changed(&self) -> bool {
        self.record();
        !self.history.borrow().undo.is_empty()
    }

    pub fn edit_link(&self) {
        format::edit_link(self.view.upcast_ref(), &self.text);
    }
}

fn is_like(a: &Kind, b: &Kind) -> bool {
    match (a, b) {
        (Kind::Item { mark: a, .. }, Kind::Item { mark: b, .. }) => {
            std::mem::discriminant(a) == std::mem::discriminant(b)
        }
        (Kind::Code { .. }, Kind::Code { .. }) => true,
        _ => a == b,
    }
}

/// The quotes and blocks of code.
fn runs(kinds: &[Kind]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (line, kind) in (0..).zip(kinds) {
        let shape = match kind {
            Kind::Quote { .. } => Shape::Rule,
            Kind::Code { .. } => Shape::Card,
            _ => continue,
        };
        let goes_on = line > 0 && kinds[line as usize - 1] == *kind;
        match runs.last_mut().filter(|_| goes_on) {
            Some(run) => run.last = line,
            None => runs.push(Run {
                shape,
                first: line,
                last: line,
            }),
        }
    }
    runs
}

fn item_margin(level: i32) -> i32 {
    MARGIN + markers::WIDTH * (level + 1)
}

const BODY_GAP: i32 = 4;

fn kind_tag(kind: &Kind) -> gtk::TextTag {
    let tag = gtk::TextTag::new(None);
    let space = |above, below| {
        tag.set_pixels_above_lines(above);
        tag.set_pixels_below_lines(below);
    };
    match kind {
        Kind::Body => space(BODY_GAP, BODY_GAP),
        Kind::Heading(size) => {
            // Against the 15 pixels of the text, as in page.css.
            const SIZES: [f64; 6] = [22.0, 20.0, 18.0, 16.0, 15.0, 14.0];
            tag.set_scale(SIZES[(size.clamp(&1, &6) - 1) as usize] / 15.0);
            tag.set_weight(700);
            space(10, 4);
        }
        Kind::Item { level, .. } => {
            tag.set_left_margin(item_margin(*level));
            space(3, 3);
        }
        Kind::Quote { .. } => {
            tag.set_left_margin(MARGIN + 14);
            space(3, 3);
        }
        Kind::PullQuote => {
            tag.set_justification(gtk::Justification::Center);
            tag.set_style(pango::Style::Italic);
            tag.set_scale(16.0 / 15.0);
            space(4, 4);
        }
        Kind::Code { .. } => {
            tag.set_family(Some(&fonts::monospace_family()));
            tag.set_left_margin(MARGIN + 12);
            tag.set_right_margin(MARGIN + 12);
            space(4, 4);
        }
        Kind::Footer => {
            tag.set_scale(13.0 / 15.0);
            tag.set_foreground_rgba(Some(&gdk::RGBA::new(0.5, 0.5, 0.5, 1.0)));
            space(BODY_GAP, BODY_GAP);
        }
    }
    tag
}
