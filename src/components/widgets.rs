use gettextrs::gettext;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, gio, glib, graphene};
use relm4::{adw, gtk};

pub struct IdAction<M> {
    pub name: &'static str,
    pub msg: fn(i64) -> M,
}

pub struct PlainAction<M> {
    pub name: &'static str,
    pub msg: fn() -> M,
}

#[derive(Clone, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub action: &'static str,
    pub target: Option<glib::Variant>,
}

pub fn id_actions<M: 'static>(
    actions: &[IdAction<M>],
    emit: impl Fn(M) + Clone + 'static,
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();

    for &IdAction { name, msg } in actions {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
        let emit = emit.clone();
        action.connect_activate(move |_, id| {
            let Some(id) = id.and_then(|value| value.get::<i64>()) else {
                return;
            };
            emit(msg(id));
        });
        group.add_action(&action);
    }
    group
}

pub fn plain_actions<M: 'static>(
    actions: &[PlainAction<M>],
    emit: impl Fn(M) + Clone + 'static,
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();

    for &PlainAction { name, msg } in actions {
        let action = gio::SimpleAction::new(name, None);
        let emit = emit.clone();
        action.connect_activate(move |_, _| emit(msg()));
        group.add_action(&action);
    }
    group
}

pub fn fill_menu(menu: &gio::Menu, entries: &[MenuEntry]) {
    menu.remove_all();

    for entry in entries {
        let item = gio::MenuItem::new(Some(&entry.label), None);
        if let Some(icon) = menu_icon(entry.action) {
            item.set_icon(&gio::ThemedIcon::new(icon));
        }
        item.set_action_and_target_value(Some(entry.action), entry.target.as_ref());
        menu.append_item(&item);
    }
}

/// The design's icon for a menu action; actions without one show their label only.
pub(super) fn menu_icon(action: &str) -> Option<&'static str> {
    Some(match action {
        "chat.pin" | "topic.pin" | "saved.pin" => "ggram-pin-symbolic",
        "chat.mute" | "header.mute" | "topic.mute" => "ggram-muted-symbolic",
        "chat.unmute" | "header.unmute" | "topic.unmute" | "community.mute" => {
            "ggram-bell-symbolic"
        }
        "chat.read" | "topic.read" | "attention.read-mentions" | "attention.read-reactions" => {
            "ggram-double-check-symbolic"
        }
        "chat.archive" => "ggram-archive-symbolic",
        "chat.folders" => "ggram-folder-symbolic",
        "win.preview-chat" => "ggram-eye-symbolic",
        "win.open-window" => "ggram-pip-out-symbolic",
        "chat.leave-folder" => "ggram-close-symbolic",
        "header.schedule" | "send.later" | "picker.later" | "msg.reschedule" => {
            "ggram-calendar-symbolic"
        }
        "header.delete" => "ggram-delete-symbolic",
        "header.auto-delete" => "ggram-clock-symbolic",
        "header.wallpaper" => "ggram-picture-symbolic",
        "header.create-group" => "ggram-users-symbolic",
        "header.theme" => "ggram-palette-symbolic",
        "send.silent" | "picker.silent" => "ggram-muted-symbolic",
        "send.online" => "ggram-person-symbolic",
        "msg.send-now" | "picker.send" => "ggram-send-symbolic",
        "topic.edit" | "tag.name" | "picker.caption" => "ggram-edit-symbolic",
        "tag.filter" => "ggram-search-symbolic",
        "tag.delete" | "saved.delete" => "ggram-delete-symbolic",
        "community.group" | "community.ungroup" => "ggram-chats-symbolic",
        "community-list.edit" => "ggram-edit-symbolic",
        "community-list.add" => "list-add-symbolic",
        "picker.forget"
        | "community-list.remove"
        | "found.forget-person"
        | "found.forget-recent" => "ggram-close-symbolic",
        "picker.svg" => "ggram-shapes-symbolic",
        "picker.png" => "ggram-picture-symbolic",
        "picker.moving" => "ggram-play-symbolic",
        "topic.close" => "ggram-lock-symbolic",
        "topic.hide" | "topics.general" | "archive.hide" => "ggram-eye-symbolic",
        "topic.link" | "msg.copy-link" => "ggram-link-symbolic",
        "topic.delete" => "ggram-delete-symbolic",
        "topics.messages" | "header.topics" => "ggram-chats-symbolic",
        "header.info" | "topics.info" => "ggram-info-symbolic",
        "win.close-chat" => "ggram-close-symbolic",
        "win.account" => "ggram-person-symbolic",
        "win.add-account" => "ggram-person-add-symbolic",
        "win.lock" => "ggram-lock-symbolic",
        "removal.clear" => "ggram-clear-symbolic",
        "removal.delete" => "ggram-delete-symbolic",
        "msg.reply" | "msg.reply-elsewhere" | "reply.elsewhere" => "ggram-reply-symbolic",
        "msg.copy" | "msg.copy-part" | "msg.copy-image" => "ggram-copy-symbolic",
        "msg.emoji-sets" | "picker.set" => "ggram-emoji-symbolic",
        "msg.translate" | "header.translate" | "translation.language" => "ggram-globe-symbolic",
        "translation.keep" => "ggram-check-symbolic",
        "translation.hide" => "ggram-close-symbolic",
        "msg.transcribe" => "insert-text-symbolic",
        "msg.copy-transcript" => "ggram-copy-symbolic",
        "msg.save-gif" | "msg.save-as" | "picker.save" | "picker.original" => {
            "ggram-download-symbolic"
        }
        "msg.pin" | "msg.unpin" => "ggram-pin-symbolic",
        "msg.person" | "msg.profile" => "ggram-person-symbolic",
        "msg.write-to" => "ggram-chats-symbolic",
        "msg.mention" => "ggram-mention-symbolic",
        "msg.search-from" => "ggram-search-symbolic",
        "msg.stop-poll" => "ggram-stop-symbolic",
        "msg.report" => "ggram-report-symbolic",
        "msg.statistics" => "ggram-poll-symbolic",
        "msg.forward" => "ggram-forward-symbolic",
        "msg.select" | "msg.select-picture" => "ggram-select-symbolic",
        "msg.edit" => "ggram-edit-symbolic",
        "msg.cancel-edit" => "ggram-close-symbolic",
        "msg.favorite" | "picker.favorite" => "ggram-star-symbolic",
        "msg.open-media" => "ggram-emoji-symbolic",
        "msg.delete" | "picker.delete" => "ggram-delete-symbolic",
        "mark.edit" => "ggram-edit-symbolic",
        "mark.style" => "ggram-fill-symbolic",
        "mark.flip" => "ggram-swap-symbolic",
        "mark.duplicate" => "ggram-copy-symbolic",
        "mark.raise" => "ggram-up-symbolic",
        "mark.delete" => "ggram-delete-symbolic",
        "reply.show" => "ggram-eye-symbolic",
        "forward.sender" => "ggram-person-symbolic",
        "forward.caption" => "ggram-chats-symbolic",
        "forward.recipient" => "ggram-forward-symbolic",
        "link.place" => "ggram-swap-symbolic",
        "link.size" => "ggram-resize-symbolic",
        "link.choose" => "ggram-globe-symbolic",
        "folder.edit" => "ggram-edit-symbolic",
        "member.promote" => "ggram-star-symbolic",
        "member.restrict" => "ggram-lock-symbolic",
        "member.unban" => "ggram-check-symbolic",
        "member.delete" => "ggram-delete-symbolic",
        "invite.copy" => "ggram-copy-symbolic",
        "invite.share" => "ggram-forward-symbolic",
        "invite.qr" => "ggram-qr-symbolic",
        "invite.edit" => "ggram-edit-symbolic",
        "invite.revoke.delete" | "invite.delete" => "ggram-delete-symbolic",
        "folder.delete" => "ggram-delete-symbolic",
        "folder.create" => "ggram-folder-symbolic",
        "attach.files" => "ggram-attach-symbolic",
        "attach.camera" => "ggram-camera-symbolic",
        "attach.poll" => "ggram-poll-symbolic",
        "attach.contact" => "ggram-person-symbolic",
        "attach.location" => "ggram-location-symbolic",
        "attach.article" => "ggram-instant-view-symbolic",
        "article.body" => "insert-text-symbolic",
        "article.quote" | "article.folded-quote" => "ggram-quote-symbolic",
        "article.pull-quote" => "format-justify-center-symbolic",
        "article.code" => "ggram-code-symbolic",
        "article.footer" => "ggram-info-symbolic",
        "article.bullets" => "view-list-bullet-symbolic",
        "article.numbers" => "view-list-ordered-symbolic",
        "article.checks" => "ggram-select-symbolic",
        "article.indent" => "format-indent-more-symbolic",
        "article.outdent" => "format-indent-less-symbolic",
        "article.photo" => "ggram-attach-symbolic",
        "article.table" => "ggram-table-symbolic",
        "article.formula" => "ggram-formula-symbolic",
        "article.divider" => "list-remove-symbolic",
        "article.object-edit" | "article.object-caption" => "ggram-edit-symbolic",
        "article.object-delete" => "ggram-delete-symbolic",
        "table.row-above" | "table.row-below" => "list-add-symbolic",
        "table.column-left" | "table.column-right" => "list-add-symbolic",
        "table.align-left" => "format-justify-left-symbolic",
        "table.align-center" => "format-justify-center-symbolic",
        "table.align-right" => "format-justify-right-symbolic",
        "table.delete-row" | "table.delete-column" => "ggram-delete-symbolic",
        _ => return None,
    })
}

/// Small print below the rows of a group.
pub fn hint(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["caption", "dim-label"])
        .xalign(0.0)
        .wrap(true)
        .margin_top(6)
        .margin_start(12)
        .margin_end(12)
        .build()
}

pub fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// An opening menu.
pub struct MenuParts {
    pub popover: gtk::Popover,
    /// A card above the items, hidden while it is empty.
    pub slot: gtk::Box,
    pub items: gtk::Box,
}

/// Capture phase, so a link label doesn't take the click first.
pub fn add_context_menu(widget: &impl IsA<gtk::Widget>, menu: &gio::Menu) {
    let _ = add_context_menu_with(widget, menu, |_, _| {}, |_| {});
}

/// `prepare` runs at each opening with the clicked point and may refill the menu.
/// `on_open` runs after it, before the popover shows, and may add to it.
///
/// Returns what opens the menu at a point of the widget.
pub fn add_context_menu_with(
    widget: &impl IsA<gtk::Widget>,
    menu: &gio::Menu,
    prepare: impl Fn(f64, f64) + Clone + 'static,
    on_open: impl Fn(&MenuParts) + 'static,
) -> impl Fn(f64, f64) + Clone + 'static {
    let (weak, menu, on_open) = (widget.downgrade(), menu.clone(), Rc::new(on_open));
    let open = move |x: f64, y: f64| {
        prepare(x, y);
        let widget = weak.upgrade().map(Cast::upcast);
        popup_menu(widget.as_ref(), &menu, x, y, &*on_open);
    };

    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let open_menu = open.clone();
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        open_menu(x, y);
    });
    widget.add_controller(click);

    let long_press = gtk::GestureLongPress::builder().touch_only(true).build();
    let open_menu = open.clone();
    long_press.connect_pressed(move |gesture, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        open_menu(x, y);
    });
    widget.add_controller(long_press);
    open
}

/// A new popover per opening, unparented after it closes. The unparent waits for idle
/// so the clicked item can still find its actions through the ancestors.
///
/// Not a `PopoverMenu`: GTK draws no icons beside regular menu items, and the design has an
/// icon column, a separated red Delete and the reaction row as its own card above the menu.
pub fn popup_menu(
    parent: Option<&gtk::Widget>,
    menu: &gio::Menu,
    x: f64,
    y: f64,
    on_open: &impl Fn(&MenuParts),
) -> Option<gtk::Popover> {
    let parent = parent.filter(|_| menu.n_items() > 0)?;

    let slot = gtk::Box::builder()
        .css_classes(["menu-card", "menu-reactions"])
        .halign(gtk::Align::Start)
        .visible(false)
        .build();
    let items = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["menu-card", "menu-items"])
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content.append(&slot);
    content.append(&items);

    let popover = menu_popover(parent, x, y);
    popover.set_child(Some(&content));

    for index in 0..menu.n_items() {
        let Some(action) = menu
            .item_attribute_value(index, "action", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
        else {
            continue;
        };
        let label = menu
            .item_attribute_value(index, "label", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
            .unwrap_or_default();
        let target = menu.item_attribute_value(index, "target", None);
        if is_destructive(&action) && items.first_child().is_some() {
            items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let icon = menu_icon(&action);
        items.append(&menu_button(
            &popover,
            &label,
            icon,
            &action,
            target.as_ref(),
        ));
    }
    let parts = MenuParts {
        popover,
        slot,
        items,
    };
    on_open(&parts);
    parts.popover.popup();
    Some(parts.popover)
}

/// A menu's card with something else than lines in it. `fill` gets the menu.
pub fn popup_card(
    parent: &gtk::Widget,
    (x, y): (f64, f64),
    content: &impl IsA<gtk::Widget>,
    fill: impl FnOnce(&gtk::Popover),
) {
    let card = gtk::Box::builder()
        .css_classes(["menu-card", "menu-items"])
        .build();
    card.append(content);
    let popover = menu_popover(parent, x, y);
    popover.set_child(Some(&card));
    fill(&popover);
    popover.popup();
}

fn menu_popover(parent: &gtk::Widget, x: f64, y: f64) -> gtk::Popover {
    let popover = gtk::Popover::builder()
        .has_arrow(false)
        .halign(gtk::Align::Start)
        .css_classes(["message-menu"])
        .build();
    let (host, x, y) = menu_host(parent, x, y);
    popover.set_parent(&host);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover
}

/// What a menu hangs on. A list scrolls all of a row into view as soon as the focus is inside it,
/// and that includes the row's own popovers, so a row's menu hangs on what is around the list.
/// The list itself closes a popover at once, and what has no layout manager doesn't place one.
fn menu_host(parent: &gtk::Widget, x: f64, y: f64) -> (gtk::Widget, f64, f64) {
    let point = gtk::graphene::Point::new(x as f32, y as f32);
    parent
        .ancestor(gtk::ListView::static_type())
        .and_then(|list| {
            let around = std::iter::successors(list.parent(), WidgetExt::parent)
                .find(|around| around.layout_manager().is_some())?;
            let point = parent.compute_point(&around, &point)?;
            Some((around, point.x().into(), point.y().into()))
        })
        .unwrap_or_else(|| (parent.clone(), x, y))
}

fn is_destructive(action: &str) -> bool {
    action.ends_with(".delete")
}

pub fn menu_button(
    popover: &gtk::Popover,
    label: &str,
    icon_name: Option<&str>,
    action: &str,
    target: Option<&glib::Variant>,
) -> gtk::Button {
    let (button, _) = menu_item(label, icon_name);
    if is_destructive(action) {
        button.add_css_class("destructive");
    }
    // The target goes first: GtkActionable warns on a type mismatch otherwise.
    button.set_action_target_value(target);
    button.set_action_name(Some(action));
    let popover = popover.downgrade();
    button.connect_clicked(move |_| {
        if let Some(popover) = popover.upgrade() {
            popover.popdown();
        }
    });
    button
}

/// A menu's item without an action, and its label.
pub fn menu_item(label: &str, icon_name: Option<&str>) -> (gtk::Button, gtk::Label) {
    let icon = gtk::Image::builder().pixel_size(16).build();
    icon.set_icon_name(icon_name);
    let label = gtk::Label::builder().label(label).xalign(0.0).build();
    let content = gtk::Box::builder().spacing(12).build();
    content.append(&icon);
    content.append(&label);
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "menu-item"])
        .build();
    (button, label)
}

/// Hides or shows the chat list. Copies outside the list show only while it is hidden.
pub fn sidebar_button(is_in_sidebar: bool) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name("ggram-sidebar-symbolic")
        .tooltip_text(gettext("Toggle Chat List"))
        .action_name("win.toggle-sidebar")
        .valign(gtk::Align::Center)
        .visible(is_in_sidebar)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Toggle Chat List",
    ))]);

    // The outermost split view holds the chat list, an inner one the profile panel.
    button.connect_root_notify(move |button| {
        let mut split = None;
        let mut ancestor = button.parent();
        while let Some(widget) = ancestor {
            ancestor = widget.parent();
            // Only the chat list is on this side. A chat's own window has none.
            split = widget
                .downcast::<adw::OverlaySplitView>()
                .ok()
                .filter(|split| split.sidebar_position() == gtk::PackType::Start)
                .or(split);
        }
        let Some(split) = split else {
            return;
        };
        let update = {
            let button = button.downgrade();
            move |split: &adw::OverlaySplitView| {
                if let Some(button) = button.upgrade() {
                    button.set_visible(
                        !split.is_collapsed() && split.shows_sidebar() == is_in_sidebar,
                    );
                }
            }
        };
        update(&split);
        split.connect_show_sidebar_notify(update.clone());
        split.connect_collapsed_notify(update);
    });
    button
}

pub fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    accept_label: &str,
    on_accept: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    let cancel = gettext("_Cancel");
    dialog.add_responses(&[("cancel", &cancel), ("accept", accept_label)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("accept"), move |_, _| on_accept());
    dialog.present(Some(parent));
}

/// Whatever closes the dialog (the button, Escape, a click beside it) asks first, as long as
/// `question` has a heading and a text. `force_close` closes without asking.
pub fn ask_before_closing(
    dialog: &impl IsA<adw::Dialog>,
    question: impl Fn() -> Option<(String, String)> + 'static,
) {
    stop_or_ask_before_closing(dialog, || false, question);
}

/// Like `ask_before_closing`, but while the dialog is at work it only stops that: `stop` tells
/// whether there was something to stop.
pub fn stop_or_ask_before_closing(
    dialog: &impl IsA<adw::Dialog>,
    stop: impl Fn() -> bool + 'static,
    question: impl Fn() -> Option<(String, String)> + 'static,
) {
    let dialog = dialog.upcast_ref::<adw::Dialog>();
    dialog.set_can_close(false);
    dialog.connect_close_attempt(move |dialog| {
        if stop() {
            return;
        }
        let Some((heading, body)) = question() else {
            dialog.force_close();
            return;
        };
        let closing = dialog.clone();
        confirm(dialog, &heading, &body, &gettext("_Discard"), move || {
            closing.force_close();
        });
    });
}

/// Fits an open dialog to its content again: on its own it keeps the height it opened with.
pub fn refit(dialog: &adw::Dialog) {
    if let Some(content) = dialog.child() {
        let (_, height, ..) = content.measure(gtk::Orientation::Vertical, dialog.content_width());
        dialog.set_content_height(height);
    }
}

pub fn ask_before_discarding(
    dialog: &impl IsA<adw::Dialog>,
    is_changed: impl Fn() -> bool + 'static,
) {
    ask_before_closing(dialog, move || is_changed().then(changes_question));
}

pub fn changes_question() -> (String, String) {
    (
        gettext("Discard Changes?"),
        gettext("Are you sure you want to discard all changes?"),
    )
}

/// For dialogs that a click beside them doesn't close.
pub const KEEP_OPEN_CLASS: &str = "keep-open";

/// libadwaita closes only its bottom sheets that way. Questions still wait for an answer.
pub fn close_dialogs_on_outside_click(window: &adw::ApplicationWindow) {
    let click = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let clicked = window.downgrade();
    click.connect_pressed(move |_, _, x, y| {
        let dialog = clicked
            .upgrade()
            .and_then(|window| dialog_beside(&window, x, y));
        if let Some(dialog) = dialog {
            dialog.close();
        }
    });
    window.add_controller(click);
}

/// A search field keeps Escape to itself: for its `stop-search`, to do what the key does
/// elsewhere.
pub fn leave_search(entry: &gtk::SearchEntry) {
    if let Some(popover) = entry.ancestor(gtk::Popover::static_type()) {
        let _ = popover
            .downcast::<gtk::Popover>()
            .map(|popover| popover.popdown());
    } else if let Some(dialog) = entry.ancestor(adw::Dialog::static_type()) {
        let _ = dialog
            .downcast::<adw::Dialog>()
            .map(|dialog| dialog.close());
    } else {
        let _ = entry.activate_action("win.escape", None);
    }
}

/// The open dialog, if the point is outside of it and that should close it.
fn dialog_beside(window: &adw::ApplicationWindow, x: f64, y: f64) -> Option<adw::Dialog> {
    let dialog = window.visible_dialog()?;
    if dialog.is::<adw::AlertDialog>() || dialog.has_css_class(KEEP_OPEN_CLASS) {
        return None;
    }

    // Narrow windows have a "bottom-sheet" instead, which closes by itself.
    let child = |parent: &gtk::Widget, name: &str| {
        std::iter::successors(parent.first_child(), |widget| widget.next_sibling())
            .find(|widget| widget.css_name() == name)
    };
    let sheet = child(&child(&dialog.first_child()?, "floating-sheet")?, "sheet")?;
    let point = gtk::graphene::Point::new(x as f32, y as f32);
    let is_inside = sheet.compute_bounds(window)?.contains_point(&point);
    (!is_inside).then_some(dialog)
}

/// Keeps the `dark` class of every window, which the colours in `base.css` go by, up to date.
/// That includes windows GTK makes, such as the one for picking a color.
pub fn track_dark_style() {
    let sync = |windows: &gio::ListModel| {
        let is_dark = adw::StyleManager::default().is_dark();
        for window in windows.iter::<gtk::Widget>().flatten() {
            if is_dark {
                window.add_css_class("dark");
            } else {
                window.remove_css_class("dark");
            }
        }
    };
    let windows = gtk::Window::toplevels();
    sync(&windows);
    windows.connect_items_changed(move |windows, _, _, added| {
        if added == 0 {
            return;
        }
        // A window joins the list before it is built, and setting its classes would undo this.
        let windows = windows.clone();
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            sync(&windows);
            glib::ControlFlow::Break
        });
    });
    adw::StyleManager::default().connect_dark_notify(move |_| sync(&windows));
}

/// Off when the desktop asks for reduced motion (`gtk-enable-animations`).
pub fn animations_enabled() -> bool {
    gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations())
}

/// The desktop's window button layout ("close,minimize:menu") without minimize and maximize.
pub fn close_only_layout() -> Option<String> {
    let layout = gtk::Settings::default()?.gtk_decoration_layout()?;
    let sides = layout.split(':').map(|side| {
        side.split(',')
            .filter(|button| !matches!(*button, "minimize" | "maximize"))
            .collect::<Vec<_>>()
            .join(",")
    });
    Some(sides.collect::<Vec<_>>().join(":"))
}

/// Lets a drag that starts on a header bar button move the window, as on the empty part of
/// the bar. A plain click still reaches the button.
pub fn drag_moves_window(button: &gtk::Button) {
    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    drag.connect_drag_update(|drag, dx, dy| {
        let Some(button) = drag.widget() else {
            return;
        };
        if button.drag_check_threshold(0, 0, dx as i32, dy as i32) {
            drag.set_state(gtk::EventSequenceState::Claimed);
            begin_window_move(drag, &button);
        }
    });
    button.add_controller(drag);
}

fn begin_window_move(drag: &gtk::GestureDrag, widget: &gtk::Widget) -> Option<()> {
    let native = widget.native()?;
    let toplevel = native.surface()?.downcast::<gdk::Toplevel>().ok()?;
    let (x, y) = drag.start_point()?;
    let point = graphene::Point::new(x as f32, y as f32);
    let point = widget.compute_point(&native, &point)?;
    let (offset_x, offset_y) = native.surface_transform();
    toplevel.begin_move(
        &drag.device()?,
        drag.current_button() as i32,
        f64::from(point.x()) + offset_x,
        f64::from(point.y()) + offset_y,
        drag.current_event_time(),
    );
    drag.reset();
    Some(())
}

/// Buttons of one choice: clicking one marks it `selected` and clears the others.
pub fn choice_buttons(
    buttons: &[gtk::Button],
    selected: Option<usize>,
    on_pick: impl Fn(usize) + Clone + 'static,
) {
    for (index, button) in buttons.iter().enumerate() {
        if Some(index) == selected {
            button.add_css_class("selected");
        }
        let (all, on_pick) = (buttons.to_vec(), on_pick.clone());
        button.connect_clicked(move |_| {
            for (other_index, other) in all.iter().enumerate() {
                if other_index == index {
                    other.add_css_class("selected");
                } else {
                    other.remove_css_class("selected");
                }
            }
            on_pick(index);
        });
    }
}

#[cfg(test)]
mod tests {
    /// GTK only shows its sign for a missing picture, and nobody hears of it.
    #[test]
    fn the_app_has_all_its_icons() {
        let list = include_str!("../../data/ggram.gresource.xml");
        for file in std::fs::read_dir("data/icons").unwrap().flatten() {
            let name = file.file_name().into_string().unwrap();
            assert!(list.contains(&format!(">icons/{name}<")), "{name}");
        }
    }
}
