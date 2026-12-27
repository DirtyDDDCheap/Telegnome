//! Picks the theme of a private chat, which the other person sees as well.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::{ChatTheme, InputBackground, InputChatTheme};
use tdlib_rs::functions;
use tdlib_rs::types::{EmojiChatTheme, InputBackgroundRemote, InputChatThemeEmoji};

use super::backdrop::{Backdrop, Look};
use super::{average, css, is_dark, shade_of};
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::preferences::{self, ColorTheme};
use crate::modules::store::SharedStore;

const TILE: (i32, i32) = (88, 118);

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    store: &SharedStore,
    chat_id: i64,
    on_error: impl Fn(String) + 'static,
) {
    let (themes, current, name) = {
        let store = store.borrow();
        let Some(chat) = store.chats.get(&chat_id) else {
            return;
        };
        let current = match &chat.theme {
            Some(ChatTheme::Emoji(theme)) => Some(theme.name.clone()),
            _ => None,
        };
        (
            store.chat_themes.clone(),
            current,
            store.display_title(chat),
        )
    };
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(3)
        .max_children_per_line(4)
        .homogeneous(true)
        .column_spacing(8)
        .row_spacing(8)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(12)
        .css_classes(["wallpaper-grid"])
        .build();
    let about = gtk::Label::builder()
        .label(gettext("Theme will be also applied for {name}").replace("{name}", &name))
        .css_classes(["dim-label", "caption"])
        .wrap(true)
        .justify(gtk::Justification::Center)
        .margin_top(6)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&about);
    content.append(&grid);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&content)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder()
        .title(gettext("Select Theme"))
        .content_width(420)
        .content_height(480)
        .child(&view)
        .build();

    let on_error: Rc<dyn Fn(String)> = Rc::new(on_error);
    let add = |tile: gtk::Widget, theme: Option<String>, label: &str| {
        let button = gtk::Button::builder()
            .child(&tile)
            .tooltip_text(label)
            .css_classes(["flat", "wallpaper-choice"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(label)]);
        if theme == current {
            button.add_css_class("selected");
        }
        let (dialog, on_error) = (dialog.downgrade(), on_error.clone());
        button.connect_clicked(move |_| {
            set(chat_id, theme.clone(), on_error.clone());
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        grid.append(&button);
    };
    let none = gtk::Label::new(Some(&gettext("No Theme")));
    none.set_wrap(true);
    none.set_justify(gtk::Justification::Center);
    add(framed(&none).upcast(), None, &gettext("No Theme"));
    for theme in &themes {
        add(tile(theme).upcast(), Some(theme.name.clone()), &theme.name);
    }
    dialog.present(Some(parent));
}

fn framed(content: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let frame = gtk::Overlay::builder()
        .child(content)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["wallpaper-frame"])
        .build();
    frame.set_size_request(TILE.0, TILE.1);
    frame
}

/// What the settings keep of a theme.
pub fn chosen(theme: &EmojiChatTheme) -> ColorTheme {
    let settings = shade_of(theme, is_dark());
    ColorTheme {
        name: theme.name.clone(),
        accent: settings.accent_color,
        bubble: settings.outgoing_message_fill.as_ref().map(average),
    }
}

/// Gives all chats the wallpaper of a theme, for the light or the dark, whichever shows.
/// Without a theme the wallpaper goes too, unless the user picked it.
pub async fn set_for_all(
    store: &SharedStore,
    theme: Option<EmojiChatTheme>,
    previous: Option<String>,
) -> Result<(), TdError> {
    let is_dark = is_dark();
    let background_of = |theme: &EmojiChatTheme| shade_of(theme, is_dark).background.clone();
    if let Some(background) = theme.as_ref().and_then(background_of) {
        let remote = InputBackground::Remote(InputBackgroundRemote {
            background_id: background.id,
        });
        let input = (background.id != 0).then_some(remote);
        let kind = Some(background.r#type);
        call(functions::set_default_background(
            input,
            kind,
            is_dark,
            client_id(),
        ))
        .await?;
        preferences::update(|preferences| preferences.wallpaper = true);
        return Ok(());
    }
    let is_from_theme = {
        let store = store.borrow();
        let mut themes = store.chat_themes.iter();
        let previous = themes.find(|theme| Some(&theme.name) == previous.as_ref());
        let given = previous.and_then(background_of).map(|given| given.id);
        let current = store.default_backgrounds[usize::from(is_dark)].as_ref();
        given.is_some() && given == current.map(|current| current.id)
    };
    if is_from_theme {
        call(functions::delete_default_background(is_dark, client_id())).await?;
    }
    Ok(())
}

/// The background, two messages on it and the emoji that is the theme's name.
pub fn tile(theme: &EmojiChatTheme) -> gtk::Overlay {
    let settings = shade_of(theme, is_dark());
    let backdrop = Backdrop::small();
    backdrop.show(settings.background.clone().map(|background| Look {
        background,
        dimming: 0,
    }));
    let frame = framed(backdrop.widget());
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(10)
        .margin_start(8)
        .margin_end(8)
        .build();
    let own = settings
        .outgoing_message_fill
        .as_ref()
        .map_or(settings.accent_color, average);
    let theirs = if is_dark() { 0x002e_2e32 } else { 0x00ff_ffff };
    for (color, align) in [(own, gtk::Align::End), (theirs, gtk::Align::Start)] {
        content.append(&line(color, align));
    }
    let emoji = gtk::Label::builder()
        .label(&theme.name)
        .css_classes(["theme-emoji"])
        .valign(gtk::Align::End)
        .vexpand(true)
        .margin_bottom(8)
        .build();
    content.append(&emoji);
    frame.add_overlay(&content);
    frame
}

/// The app's own look.
pub fn no_theme_tile() -> gtk::Overlay {
    let label = gtk::Label::builder()
        .label(gettext("Default"))
        .css_classes(["caption"])
        .build();
    let ground = gtk::Overlay::builder()
        .child(&label)
        .css_classes(["chat-ground", "chat-wallpaper"])
        .build();
    framed(&ground)
}

fn line(color: i32, align: gtk::Align) -> gtk::Label {
    let line = gtk::Label::builder().halign(align).build();
    // Drawn as text on its own color: a style of its own for each tile would need a provider.
    line.set_markup(&format!(
        "<span background=\"{0}\" foreground=\"{0}\">\u{2003}\u{2003}\u{2003}</span>",
        css(color)
    ));
    line
}

fn set(chat_id: i64, theme: Option<String>, on_error: Rc<dyn Fn(String)>) {
    let theme = theme.map(|name| InputChatTheme::Emoji(InputChatThemeEmoji { name }));
    relm4::spawn_local(async move {
        if let Err(error) = call(functions::set_chat_theme(chat_id, theme, client_id())).await {
            on_error(error.to_string());
        }
    });
}
