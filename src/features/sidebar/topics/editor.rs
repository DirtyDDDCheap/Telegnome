//! The dialog that makes or changes a topic: its name and icon.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::{adw, gtk};
use tdlib_rs::enums::{ForumTopicInfo as Answer, Stickers};
use tdlib_rs::functions;
use tdlib_rs::types::{ForumTopicIcon, ForumTopicInfo};

use crate::components::custom_emoji::{self, CustomEmoji};
use crate::components::topic_icon::{COLORS, TopicIcon, TopicMark};
use crate::components::widgets::ask_before_discarding;
use crate::libs::tdlib::{TdError, call, client_id};

const NAME_MAX: i32 = 128;
const PREVIEW: i32 = 64;
const EMOJI: i32 = 32;

struct Editor {
    chat_id: i64,
    /// `None` for a new topic.
    topic: Option<ForumTopicInfo>,
    name: adw::EntryRow,
    icon: RefCell<ForumTopicIcon>,
    preview: TopicIcon,
    icons: gtk::FlowBox,
    icon_ids: RefCell<Vec<i64>>,
    is_sending: Cell<bool>,
}

/// `on_made` gets the id of a new topic.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    topic: Option<ForumTopicInfo>,
    on_made: impl Fn(i32) + 'static,
) {
    let (title, action) = if topic.is_some() {
        (gettext("Edit Topic"), gettext("Done"))
    } else {
        (gettext("New Topic"), gettext("Create"))
    };
    let editor = Rc::new(Editor {
        chat_id,
        name: adw::EntryRow::builder()
            .title(gettext("Topic Name"))
            .max_length(NAME_MAX)
            .text(topic.as_ref().map_or("", |topic| topic.name.as_str()))
            .build(),
        icon: RefCell::new(topic.as_ref().map_or_else(
            || ForumTopicIcon {
                color: COLORS[0].0,
                custom_emoji_id: 0,
            },
            |topic| topic.icon.clone(),
        )),
        preview: TopicIcon::new(PREVIEW),
        icons: gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(6)
            .max_children_per_line(8)
            .css_classes(["topic-icons"])
            .build(),
        icon_ids: RefCell::default(),
        is_sending: Cell::default(),
        topic,
    });

    let save = gtk::Button::builder()
        .label(action)
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&editor.page()));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(400)
        .content_height(520)
        .child(&view)
        .build();

    let refresh = {
        let (editor, save) = (Rc::downgrade(&editor), save.downgrade());
        move || {
            if let (Some(editor), Some(save)) = (editor.upgrade(), save.upgrade()) {
                editor.show_icon();
                save.set_sensitive(editor.is_ready());
            }
        }
    };
    refresh();
    let changed = refresh.clone();
    editor.name.connect_changed(move |_| changed());
    let button = save.clone();
    editor.name.connect_entry_activated(move |_| {
        button.activate();
    });

    let (weak, closed) = (Rc::downgrade(&editor), dialog.downgrade());
    let on_made = Rc::new(on_made);
    save.connect_clicked(move |_| {
        let Some(editor) = weak.upgrade() else {
            return;
        };
        editor.is_sending.set(true);
        refresh();
        let (closed, toasts) = (closed.clone(), toasts.clone());
        let (refresh, on_made) = (refresh.clone(), on_made.clone());
        relm4::spawn_local(async move {
            let result = editor.send().await;
            editor.is_sending.set(false);
            refresh();
            match result {
                Ok(made) => {
                    if let Some(dialog) = closed.upgrade() {
                        dialog.force_close();
                    }
                    if let Some(id) = made {
                        on_made(id);
                    }
                }
                Err(error) => {
                    let text = error.to_string();
                    let toast = adw::Toast::builder().title(text).use_markup(false).build();
                    toasts.add_toast(toast);
                }
            }
        });
    });
    editor.load_icons();
    let weak = Rc::downgrade(&editor);
    let first = editor.typed();
    ask_before_discarding(&dialog, move || {
        weak.upgrade().is_some_and(|editor| editor.typed() != first)
    });
    let name = editor.name.clone();
    // The widgets' handlers hold the editor weakly.
    let kept = RefCell::new(Some(editor));
    dialog.connect_closed(move |_| drop(kept.take()));
    dialog.present(Some(parent));
    name.grab_focus();
}

impl Editor {
    fn typed(&self) -> (String, ForumTopicIcon) {
        (
            self.name.text().trim().to_owned(),
            self.icon.borrow().clone(),
        )
    }

    fn is_general(&self) -> bool {
        self.topic.as_ref().is_some_and(|topic| topic.is_general)
    }

    fn page(self: &Rc<Self>) -> adw::PreferencesPage {
        let preview = gtk::Button::builder()
            .child(&self.preview.root)
            .css_classes(["flat", "circular", "topic-preview"])
            .halign(gtk::Align::Center)
            .build();
        // Telegram lets nobody change the colour of a topic that exists.
        if self.topic.is_none() {
            let label = gettext("Change Color");
            preview.set_tooltip_text(Some(&label));
            preview.update_property(&[gtk::accessible::Property::Label(&label)]);
            let editor = Rc::downgrade(self);
            preview.connect_clicked(move |_| {
                if let Some(editor) = editor.upgrade() {
                    editor.next_color();
                }
            });
        } else {
            preview.set_can_target(false);
            preview.set_focusable(false);
        }
        let name = adw::PreferencesGroup::new();
        name.add(&preview);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .margin_top(12)
            .build();
        list.append(&self.name);
        name.add(&list);

        let page = adw::PreferencesPage::new();
        page.add(&name);
        if !self.is_general() {
            let icons = adw::PreferencesGroup::builder()
                .title(gettext("Topic Icon"))
                .build();
            icons.add(&self.icons);
            page.add(&icons);
            let editor = Rc::downgrade(self);
            self.icons.connect_child_activated(move |_, child| {
                let Some(editor) = editor.upgrade() else {
                    return;
                };
                let ids = editor.icon_ids.borrow();
                let picked = usize::try_from(child.index()).ok().and_then(|i| ids.get(i));
                if let Some(&id) = picked {
                    editor.icon.borrow_mut().custom_emoji_id = id;
                    editor.show_icon();
                }
            });
        }
        page
    }

    fn next_color(&self) {
        let mut icon = self.icon.borrow_mut();
        let current = COLORS.iter().position(|(color, _)| *color == icon.color);
        let next = current.map_or(0, |index| (index + 1) % COLORS.len());
        icon.color = COLORS[next].0;
        icon.custom_emoji_id = 0;
        drop(icon);
        self.show_icon();
    }

    fn show_icon(&self) {
        let mark = match &self.topic {
            Some(topic) if topic.is_general => TopicMark::of(topic),
            _ => TopicMark::new(&self.name.text(), &self.icon.borrow()),
        };
        self.preview.set(&mark);
    }

    /// The icons that everybody may use; the first choice is the coloured bubble.
    fn load_icons(self: &Rc<Self>) {
        if self.is_general() {
            return;
        }
        let editor = Rc::downgrade(self);
        relm4::spawn_local(async move {
            let found = call(functions::get_forum_topic_default_icons(client_id())).await;
            let Some(editor) = editor.upgrade() else {
                return;
            };
            let found = found.map_or_else(|_| Vec::new(), |Stickers::Stickers(all)| all.stickers);
            let mut ids: Vec<i64> = found.iter().filter_map(custom_emoji::id_of).collect();
            let used = editor.icon.borrow().custom_emoji_id;
            if used != 0 && !ids.contains(&used) {
                ids.insert(0, used);
            }
            ids.insert(0, 0);
            for &id in &ids {
                editor.icons.append(&editor.choice(id));
            }
            editor.icon_ids.replace(ids);
        });
    }

    fn choice(&self, id: i64) -> gtk::Widget {
        if id == 0 {
            let plain = TopicIcon::new(EMOJI);
            plain.set(&TopicMark {
                letter: "A".into(),
                color: self.icon.borrow().color,
                emoji_id: 0,
            });
            return plain.root.upcast();
        }
        let emoji = CustomEmoji::new(EMOJI);
        emoji.show(id);
        emoji.root().clone().upcast()
    }

    fn is_ready(&self) -> bool {
        !self.is_sending.get() && !self.name.text().trim().is_empty()
    }

    async fn send(&self) -> Result<Option<i32>, TdError> {
        let name = self.name.text().trim().to_owned();
        let icon = self.icon.borrow().clone();
        let Some(topic) = &self.topic else {
            let request =
                functions::create_forum_topic(self.chat_id, name, false, icon, client_id());
            let Answer::ForumTopicInfo(made) = call(request).await?;
            return Ok(Some(made.forum_topic_id));
        };
        let request = functions::edit_forum_topic(
            self.chat_id,
            topic.forum_topic_id,
            name,
            icon.custom_emoji_id != topic.icon.custom_emoji_id,
            icon.custom_emoji_id,
            client_id(),
        );
        call(request).await?;
        Ok(None)
    }
}
