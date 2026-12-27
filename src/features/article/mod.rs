//! The article editor: a message with headings, lists, tables, formulas and pictures.

mod canvas;
mod cell;
mod document;
mod editor;
mod format;
mod formula;
mod inline;
mod markers;
mod table;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, gio, glib};
use tdlib_rs::enums::{InputMessageContent, PageBlock, RichMessageSource, RichText};
use tdlib_rs::types::{
    self, Error, InputMessageRichMessage, InputMessageText, InputRichMessage, RichMessage,
    RichMessageSourceBlocks,
};

use crate::components::composer::attach::{is_photo, pick_files};
use crate::components::composer::paste;
use crate::components::widgets::{KEEP_OPEN_CLASS, confirm, icon_button, popup_menu};
use crate::features::picker::{self, Pick};
use crate::libs::tdlib::{option_bool, option_integer};
use crate::modules::rich_message;
use crate::modules::rich_text::utf16_len;
use document::{Kind, Line, Mark, plain};
use editor::{Editor, Object};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 640;
/// Until TDLib tells the real one.
const TEXT_MAX: i64 = 4096;

pub type Sending = Pin<Box<dyn Future<Output = Result<(), Error>>>>;

struct Article {
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    editor: Rc<Editor>,
    send: gtk::Button,
    on_send: Box<dyn Fn(InputMessageContent) -> Sending>,
    is_edit: bool,
    is_rtl: bool,
    /// What the object menu is about.
    clicked: RefCell<Option<gtk::TextChildAnchor>>,
    columns_max: Cell<usize>,
}

/// Whether everything in the message can be sent again.
pub fn can_edit(message: &RichMessage) -> bool {
    message
        .blocks
        .iter()
        .all(|block| document::to_input(block).is_some())
}

/// Writes a new article, or edits the `message`. The window stays until `on_send` succeeds.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    message: Option<&RichMessage>,
    chat_id: i64,
    on_send: impl Fn(InputMessageContent) -> Sending + 'static,
) {
    let editor = Editor::new();
    let send = gtk::Button::builder()
        .icon_name(if message.is_some() {
            "ggram-check-symbolic"
        } else {
            "ggram-send-symbolic"
        })
        .css_classes(["circular", "send-button"])
        .build();
    let label = if message.is_some() {
        gettext("Save")
    } else {
        gettext("Send")
    };
    send.set_tooltip_text(Some(&label));
    send.update_property(&[gtk::accessible::Property::Label(&label)]);

    let header = adw::HeaderBar::builder().show_title(false).build();
    header.pack_end(&send);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&editor.root));
    let view = adw::ToolbarView::builder()
        .top_bar_style(adw::ToolbarStyle::RaisedBorder)
        .build();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(gettext("Article"))
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .can_close(false)
        .child(&view)
        .focus_widget(&editor.view)
        .build();
    dialog.add_css_class(KEEP_OPEN_CLASS);

    if let Some(message) = message {
        editor.start_with(&document::lines_of(&message.blocks));
    } else {
        editor.start_with(&[Line::Text(Kind::Body, plain(""))]);
    }
    let article = Rc::new(Article {
        dialog: dialog.clone(),
        toasts,
        editor,
        send,
        on_send: Box::new(on_send),
        is_edit: message.is_some(),
        is_rtl: message.is_some_and(|message| message.is_rtl),
        clicked: RefCell::default(),
        columns_max: Cell::new(table::COLUMNS_MAX),
    });
    article.add_tools(&header, chat_id);
    article.add_actions();
    article.add_keys();
    article.watch();
    let weak = Rc::downgrade(&article);
    glib::spawn_future_local(async move {
        let columns = option_integer("rich_message_table_column_count_max").await;
        if let (Some(article), Some(columns)) = (weak.upgrade(), columns) {
            article.columns_max.set(columns.max(1) as usize);
        }
    });
    dialog.present(Some(parent));
}

const ACTIONS: &[&str] = &[
    "body",
    "quote",
    "folded-quote",
    "pull-quote",
    "code",
    "footer",
    "bullets",
    "numbers",
    "checks",
    "indent",
    "outdent",
    "photo",
    "table",
    "formula",
    "divider",
    "object-edit",
    "object-caption",
    "object-delete",
];

impl Article {
    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    fn add_tools(self: &Rc<Self>, header: &adw::HeaderBar, chat_id: i64) {
        let tools = gtk::Box::builder().spacing(2).build();
        let format = icon_button("format-text-rich-symbolic", &gettext("Formatting"));
        let list = icon_button("view-list-bullet-symbolic", &gettext("Lists"));
        let insert = icon_button("list-add-symbolic", &gettext("Insert"));
        let link = icon_button("insert-link-symbolic", &gettext("Link"));
        let emoji = icon_button("ggram-emoji-symbolic", &gettext("Emoji"));
        for tool in [&format, &list, &insert, &link, &emoji] {
            // The text keeps the cursor.
            tool.set_focus_on_click(false);
            tools.append(tool);
        }
        header.pack_start(&tools);

        let weak = Rc::downgrade(self);
        format.connect_clicked(move |button| {
            if let Some(article) = weak.upgrade() {
                article.show_format_menu(button);
            }
        });
        list.connect_clicked(|button| {
            show_menu(
                button,
                &[
                    (gettext("Bullet List"), "bullets"),
                    (gettext("Numbered List"), "numbers"),
                    (gettext("Checklist"), "checks"),
                    (gettext("Increase Indent"), "indent"),
                    (gettext("Decrease Indent"), "outdent"),
                ],
            );
        });
        insert.connect_clicked(|button| {
            show_menu(
                button,
                &[
                    (gettext("Photo or File"), "photo"),
                    (gettext("Table"), "table"),
                    (gettext("Formula"), "formula"),
                    (gettext("Divider"), "divider"),
                ],
            );
        });
        let weak = Rc::downgrade(self);
        link.connect_clicked(move |_| {
            if let Some(article) = weak.upgrade() {
                article.editor.end_step();
                article.editor.edit_link();
            }
        });

        let picker: RefCell<Option<gtk::Popover>> = RefCell::default();
        let weak = Rc::downgrade(self);
        emoji.connect_clicked(move |button| {
            let mut picker = picker.borrow_mut();
            let popover = picker.get_or_insert_with(|| {
                let weak = weak.clone();
                let popover = picker::popover(Rc::new(Cell::new(chat_id)), move |pick| {
                    if let Some(article) = weak.upgrade() {
                        article.pick(pick);
                    }
                });
                popover.set_position(gtk::PositionType::Bottom);
                popover.set_parent(button);
                button.connect_destroy({
                    let popover = popover.downgrade();
                    move |_| {
                        if let Some(popover) = popover.upgrade() {
                            popover.unparent();
                        }
                    }
                });
                popover
            });
            popover.popup();
        });
    }

    fn pick(&self, pick: Pick) {
        match pick {
            Pick::Emoji(text) => {
                self.editor.text.buffer.begin_user_action();
                self.editor.text.buffer.delete_selection(true, true);
                self.editor.text.buffer.insert_at_cursor(&text);
                self.editor.text.buffer.end_user_action();
            }
            Pick::CustomEmoji(text, id) => self.editor.text.insert_custom_emoji(text, id),
            Pick::Message(_) => {
                self.toast(&gettext("Stickers and GIFs can't be added to an article"));
            }
        }
    }

    /// Words first: their buttons are in a card above the kinds of lines.
    fn show_format_menu(self: &Rc<Self>, button: &gtk::Button) {
        let menu = gio::Menu::new();
        for (label, action) in [
            (gettext("Body"), "body"),
            (gettext("Quote"), "quote"),
            (gettext("Collapsed Quote"), "folded-quote"),
            (gettext("Pull Quote"), "pull-quote"),
            (gettext("Code Block"), "code"),
            (gettext("Footer"), "footer"),
        ] {
            menu.append(Some(&label), Some(&format!("article.{action}")));
        }
        let article = self.clone();
        popup_menu(Some(button.upcast_ref()), &menu, 0.0, 0.0, &move |parts| {
            let words = gtk::Grid::builder()
                .column_homogeneous(true)
                .css_classes(["article-words"])
                .build();
            for (index, command) in (0..).zip(format::COMMANDS) {
                let tool = tool_button(&command.look, &(command.label)());
                let (popover, article) = (parts.popover.clone(), article.clone());
                tool.connect_clicked(move |_| {
                    popover.popdown();
                    article.editor.end_step();
                    format::run(&article.editor.text, command.style.as_ref());
                });
                words.attach(&tool, index % 5, index / 5, 1, 1);
            }
            // Six headings in the width of five buttons.
            let headings = gtk::Box::builder().homogeneous(true).build();
            const HEADINGS: [&str; 6] = ["H1", "H2", "H3", "H4", "H5", "H6"];
            for (size, name) in (1..).zip(HEADINGS) {
                let label = gettext("Heading {size}").replace("{size}", &size.to_string());
                let tool = tool_button(&format::Look::Markup(name), &label);
                let (popover, article) = (parts.popover.clone(), article.clone());
                tool.connect_clicked(move |_| {
                    popover.popdown();
                    article.editor.toggle_kind(&Kind::Heading(size));
                });
                headings.append(&tool);
            }
            words.attach(&headings, 0, 2, 5, 1);
            // Three rows are too high for the reactions' round card.
            parts.slot.remove_css_class("menu-reactions");
            parts.slot.set_margin_bottom(2);
            parts.slot.append(&words);
            parts.slot.set_visible(true);
        });
    }

    fn add_actions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        cell::add_actions(&self.dialog, "article", ACTIONS, move |name| {
            if let Some(article) = weak.upgrade() {
                article.run(name);
            }
        });
        let weak = Rc::downgrade(self);
        self.editor.connect_object(move |button, anchor| {
            if let Some(article) = weak.upgrade() {
                article.clicked.replace(Some(anchor.clone()));
                article.show_object_menu(button, anchor);
            }
        });
    }

    fn run(self: &Rc<Self>, name: &str) {
        let editor = &self.editor;
        let item = |mark| Kind::Item { mark, level: 0 };
        match name {
            "body" => editor.toggle_kind(&Kind::Body),
            "quote" => editor.toggle_kind(&Kind::Quote { is_folded: false }),
            "folded-quote" => editor.toggle_kind(&Kind::Quote { is_folded: true }),
            "pull-quote" => editor.toggle_kind(&Kind::PullQuote),
            "code" => editor.toggle_kind(&Kind::Code {
                language: String::new(),
            }),
            "footer" => editor.toggle_kind(&Kind::Footer),
            "bullets" => editor.toggle_kind(&item(Mark::Bullet)),
            "numbers" => editor.toggle_kind(&item(Mark::Number)),
            "checks" => editor.toggle_kind(&item(Mark::Check(false))),
            "indent" => editor.indent(1),
            "outdent" => editor.indent(-1),
            "photo" => self.pick_files(),
            "table" => self.edit_table(None),
            "formula" => self.edit_formula(None),
            "divider" => editor.insert_block(PageBlock::Divider),
            "object-edit" => self.edit_object(),
            "object-caption" => self.edit_caption(),
            "object-delete" => {
                if let Some(anchor) = self.clicked.take() {
                    editor.remove_object(&anchor);
                }
            }
            _ => {}
        }
    }

    // ---- Pictures, tables and formulas ----

    fn show_object_menu(&self, button: &gtk::Widget, anchor: &gtk::TextChildAnchor) {
        let mut entries = Vec::new();
        match self.editor.object(anchor) {
            Some(Object::Block(PageBlock::Table(table))) if table::can_edit(&table) => {
                entries.push((gettext("Edit"), "object-edit"));
            }
            Some(Object::Block(PageBlock::MathematicalExpression(_)))
            | Some(Object::Inline(RichText::MathematicalExpression(_))) => {
                entries.push((gettext("Edit"), "object-edit"));
            }
            Some(Object::Block(block)) if caption_of(&mut block.clone()).is_some() => {
                entries.push((gettext("Edit Caption"), "object-caption"));
            }
            _ => {}
        }
        entries.push((gettext("Delete"), "object-delete"));
        show_menu(button, &entries);
    }

    fn edit_object(self: &Rc<Self>) {
        let Some(anchor) = self.clicked.take() else {
            return;
        };
        match self.editor.object(&anchor) {
            Some(Object::Block(PageBlock::Table(table))) => {
                self.edit_table(Some((anchor, table)));
            }
            Some(object) => self.edit_formula(Some((anchor, object))),
            None => {}
        }
    }

    fn edit_table(self: &Rc<Self>, edited: Option<(gtk::TextChildAnchor, types::PageBlockTable)>) {
        let (anchor, table) = edited.unzip();
        let table = table.unwrap_or_else(table::new_table);
        let editor = self.editor.clone();
        let columns_max = self.columns_max.get();
        table::present(&self.dialog, &table, columns_max, move |table| {
            let block = PageBlock::Table(table);
            match &anchor {
                Some(anchor) => editor.replace_object(anchor, Object::Block(block)),
                None => editor.insert_block(block),
            }
        });
    }

    fn edit_formula(self: &Rc<Self>, edited: Option<(gtk::TextChildAnchor, Object)>) {
        let expression = match edited.as_ref().map(|(_, object)| object) {
            Some(Object::Block(PageBlock::MathematicalExpression(block))) => {
                block.expression.clone()
            }
            Some(Object::Inline(RichText::MathematicalExpression(text))) => text.expression.clone(),
            _ => String::new(),
        };
        // In a line that has words, a new one goes between them.
        let has_words = {
            let line = self.editor.cursor_line();
            matches!(self.editor.lines().get(line as usize),
                Some(Line::Text(_, text)) if !document::is_blank(text))
        };
        let is_block = edited.is_none().then_some(!has_words);
        let editor = self.editor.clone();
        formula::present(
            &self.dialog,
            &expression,
            is_block,
            move |expression, is_block| {
                let block = |expression| {
                    PageBlock::MathematicalExpression(types::PageBlockMathematicalExpression {
                        expression,
                    })
                };
                let inline = |expression| {
                    RichText::MathematicalExpression(types::RichTextMathematicalExpression {
                        expression,
                    })
                };
                match &edited {
                    Some((anchor, Object::Block(_))) => {
                        editor.replace_object(anchor, Object::Block(block(expression)));
                    }
                    Some((anchor, Object::Inline(_))) => {
                        editor.replace_object(anchor, Object::Inline(inline(expression)));
                    }
                    None if is_block => editor.insert_block(block(expression)),
                    None => editor.insert_inline(inline(expression)),
                }
            },
        );
    }

    fn edit_caption(&self) {
        let Some(anchor) = self.clicked.take() else {
            return;
        };
        let Some(Object::Block(mut block)) = self.editor.object(&anchor) else {
            return;
        };
        let Some(caption) = caption_of(&mut block) else {
            return;
        };
        let text = caption
            .as_ref()
            .map_or_else(|| plain(""), |c| c.text.clone());
        let credit = caption.take().and_then(|caption| caption.credit);
        let editor = self.editor.clone();
        cell::edit_caption(&self.dialog, &text, move |text| {
            let mut block = block.clone();
            if let Some(caption) = caption_of(&mut block)
                && (!document::is_blank(&text) || credit.is_some())
            {
                let credit = credit.clone();
                *caption = Some(types::PageBlockCaption { text, credit });
            }
            editor.replace_object(&anchor, Object::Block(block));
        });
    }

    fn pick_files(&self) {
        let editor = self.editor.clone();
        pick_files(&self.dialog, move |paths| add_files(&editor, paths));
    }

    // ---- Keys and the clipboard ----

    fn add_keys(self: &Rc<Self>) {
        let editor = Rc::downgrade(&self.editor);
        format::install_keys(
            self.editor.view.upcast_ref(),
            &self.editor.text,
            move || {
                if let Some(editor) = editor.upgrade() {
                    editor.end_step();
                }
            },
        );

        let keys = gtk::EventControllerKey::builder()
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let is_handled = weak
                .upgrade()
                .is_some_and(|article| article.press(key, state));
            is_handled.into()
        });
        self.editor.view.add_controller(keys);

        let weak = Rc::downgrade(&self.editor);
        self.editor.view.connect_paste_clipboard(move |view| {
            let clipboard = view.clipboard();
            let Some(offer) = paste::offer(&clipboard) else {
                return;
            };
            view.stop_signal_emission_by_name("paste-clipboard");
            let (view, weak) = (view.clone(), weak.clone());
            glib::spawn_future_local(async move {
                match paste::read(&clipboard, offer).await {
                    Ok(paths) if paths.is_empty() => {
                        view.buffer().paste_clipboard(&clipboard, None, true);
                    }
                    Ok(paths) => {
                        if let Some(editor) = weak.upgrade() {
                            add_files(&editor, paths);
                        }
                    }
                    Err(_) => view.error_bell(),
                }
            });
        });
    }

    /// Returns whether the key did something here.
    fn press(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> bool {
        use gdk::Key;
        let editor = &self.editor;
        let is_control = state.contains(gdk::ModifierType::CONTROL_MASK);
        let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        match key {
            Key::Return | Key::KP_Enter if is_control => self.send(),
            Key::Return | Key::KP_Enter if is_shift => editor.soft_break(),
            Key::Return | Key::KP_Enter => return editor.enter(),
            Key::BackSpace if !is_control => return editor.backspace(),
            Key::space if !is_control && !is_shift => return editor.space(),
            Key::Tab | Key::ISO_Left_Tab if !is_control => {
                match editor.kind(editor.cursor_line()) {
                    Kind::Item { .. } if is_shift => editor.indent(-1),
                    Kind::Item { .. } => editor.indent(1),
                    Kind::Code { .. } if !is_shift => {
                        editor.text.buffer.begin_user_action();
                        editor.text.buffer.insert_at_cursor("    ");
                        editor.text.buffer.end_user_action();
                    }
                    _ => return false,
                }
            }
            _ if !is_control => return false,
            Key::z => editor.undo(),
            Key::Z | Key::y => editor.redo(),
            // As in the message box.
            Key::I if is_shift => self.run("quote"),
            _ => return false,
        }
        true
    }

    // ---- Sending ----

    fn watch(self: &Rc<Self>) {
        // The dialog holds the article until it is closed.
        let article = self.clone();
        self.send.connect_clicked(move |_| article.send());

        let weak = Rc::downgrade(self);
        self.dialog.connect_close_attempt(move |dialog| {
            let is_changed = weak
                .upgrade()
                .is_some_and(|article| article.editor.is_changed());
            if !is_changed {
                dialog.force_close();
                return;
            }
            let closing = dialog.clone();
            confirm(
                dialog,
                &gettext("Discard Changes?"),
                &gettext("What you wrote will be lost"),
                &gettext("_Discard"),
                move || {
                    closing.force_close();
                },
            );
        });
    }

    fn send(self: &Rc<Self>) {
        if !self.send.is_sensitive() {
            return;
        }
        let blocks = self.editor.blocks();
        if blocks.is_empty() {
            return self.toast(&gettext("You can't send an empty message."));
        }
        self.send.set_sensitive(false);
        let article = self.clone();
        glib::spawn_future_local(async move {
            let result = match article.content(&blocks).await {
                Ok(Some(content)) => (article.on_send)(content).await.map_err(|e| e.message),
                Ok(None) => {
                    article.send.set_sensitive(true);
                    return;
                }
                Err(error) => Err(error),
            };
            article.send.set_sensitive(true);
            match result {
                Ok(()) => {
                    article.dialog.force_close();
                }
                Err(error) => article.toast(&error),
            }
        });
    }

    /// A normal message when that can hold all of it. `None` when the user would rather go on.
    async fn content(&self, blocks: &[PageBlock]) -> Result<Option<InputMessageContent>, String> {
        let is_premium = option_bool("is_premium").await == Some(true);
        let text = rich_message::flatten(blocks);
        let text_max = option_integer("message_text_length_max").await;
        let is_long = i64::from(utf16_len(&text.text)) > text_max.unwrap_or(TEXT_MAX);
        let is_rich = document::needs_premium(blocks) || (is_long && is_premium);
        if is_rich && is_premium {
            return self.rich_content(blocks, &text.text).await.map(Some);
        }
        if is_rich && !self.gives_up_formatting().await {
            return Ok(None);
        }
        if is_long {
            return Err(gettext("The message is too long"));
        }
        if text.text.trim().is_empty() {
            return Err(gettext("You can't send an empty message."));
        }
        Ok(Some(InputMessageContent::InputMessageText(
            InputMessageText {
                text,
                link_preview_options: None,
                clear_draft: false,
            },
        )))
    }

    async fn rich_content(
        &self,
        blocks: &[PageBlock],
        text: &str,
    ) -> Result<InputMessageContent, String> {
        let is_over = |count: i64, max: Option<i64>| max.is_some_and(|max| count > max);
        let length = i64::from(utf16_len(text));
        if is_over(length, option_integer("rich_message_text_length_max").await)
            || is_over(
                document::count(blocks),
                option_integer("rich_message_block_count_max").await,
            )
        {
            return Err(gettext("The message is too long"));
        }
        let blocks: Option<Vec<_>> = blocks.iter().map(document::to_input).collect();
        let blocks = blocks.ok_or_else(|| gettext("Unsupported message"))?;
        Ok(InputMessageContent::InputMessageRichMessage(
            InputMessageRichMessage {
                message: InputRichMessage {
                    source: RichMessageSource::Blocks(RichMessageSourceBlocks { blocks }),
                    is_rtl: self.is_rtl,
                    detect_automatic_blocks: true,
                },
                clear_draft: false,
            },
        ))
    }

    async fn gives_up_formatting(&self) -> bool {
        let heading = if self.is_edit {
            gettext("Edit Without Formatting?")
        } else {
            gettext("Send Without Formatting?")
        };
        let question = adw::AlertDialog::new(
            Some(&heading),
            Some(&gettext(
                "This message uses rich formatting, which requires Telegram Premium.",
            )),
        );
        question.add_responses(&[
            ("cancel", &gettext("_Cancel")),
            ("remove", &gettext("Remove Formatting")),
        ]);
        question.set_response_appearance("remove", adw::ResponseAppearance::Suggested);
        question.set_close_response("cancel");
        question.choose_future(Some(&self.dialog)).await == "remove"
    }
}

fn show_menu(button: &impl IsA<gtk::Widget>, entries: &[(String, &str)]) {
    let menu = gio::Menu::new();
    for (label, action) in entries {
        menu.append(Some(label), Some(&format!("article.{action}")));
    }
    popup_menu(Some(button.upcast_ref()), &menu, 0.0, 0.0, &|_| {});
}

fn tool_button(look: &format::Look, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .tooltip_text(label)
        .css_classes(["flat"])
        .build();
    match look {
        format::Look::Icon(name) => button.set_icon_name(name),
        format::Look::Markup(markup) => {
            let text = gtk::Label::builder()
                .use_markup(true)
                .label(*markup)
                .build();
            button.set_child(Some(&text));
        }
    }
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// The caption of a picture or file; `None` for a block that has none.
fn caption_of(block: &mut PageBlock) -> Option<&mut Option<types::PageBlockCaption>> {
    Some(match block {
        PageBlock::Photo(block) => &mut block.caption,
        PageBlock::Video(block) => &mut block.caption,
        PageBlock::Animation(block) => &mut block.caption,
        PageBlock::Audio(block) => &mut block.caption,
        PageBlock::Document(block) => &mut block.caption,
        PageBlock::VoiceNote(block) => &mut block.caption,
        PageBlock::Collage(block) => &mut block.caption,
        PageBlock::Slideshow(block) => &mut block.caption,
        PageBlock::Map(block) => &mut block.caption,
        _ => return None,
    })
}

fn add_files(editor: &Editor, paths: Vec<PathBuf>) {
    for path in paths {
        editor.insert_block(file_block(&path));
    }
}

fn file_block(path: &std::path::Path) -> PageBlock {
    let size = gtk::gdk_pixbuf::Pixbuf::file_info(path).map(|(_, width, height)| (width, height));
    if let Some((width, height)) = size.filter(|_| is_photo(path)) {
        return PageBlock::Photo(types::PageBlockPhoto {
            photo: Some(types::Photo {
                has_stickers: false,
                minithumbnail: None,
                sizes: vec![types::PhotoSize {
                    r#type: String::new(),
                    photo: document::local_file(path),
                    width,
                    height,
                    progressive_sizes: Vec::new(),
                }],
            }),
            caption: None,
            url: String::new(),
            has_spoiler: false,
        });
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    PageBlock::Document(types::PageBlockDocument {
        document: types::Document {
            file_name: name.into_owned(),
            mime_type: String::new(),
            minithumbnail: None,
            thumbnail: None,
            document: document::local_file(path),
        },
        caption: None,
    })
}
