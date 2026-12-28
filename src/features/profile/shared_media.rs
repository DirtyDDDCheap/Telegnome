use gettextrs::gettext;
use std::cell::Cell;
use std::rc::Rc;

use relm4::adw::prelude::*;
use relm4::gtk::{gdk, glib};
use relm4::typed_view::grid::{RelmGridItem, TypedGridView};
use relm4::typed_view::list::{RelmListItem, TypedListView};
use relm4::{
    Component, ComponentController, ComponentParts, ComponentSender, Controller, RelmWidgetExt,
    adw, gtk,
};
use tdlib_rs::enums::{
    Count, FoundChatMessages, MessageContent, SearchMessagesFilter, UserFullInfo,
};
use tdlib_rs::functions;
use tdlib_rs::types::Message;

use super::chat_rows::{ChatRows, Source};
use crate::components::cover::Cover;
use crate::components::links;
use crate::components::name_tag;
use crate::components::touchpad;
use crate::features::media::downloads::{self, Watch};
use crate::features::media::{self as media, Media, MediaKind, viewer};
use crate::features::members::{
    self, Group, MemberList, MemberListInit, MemberListMsg, MemberListOutput,
};
use crate::features::player::Origin;
use crate::libs::format;
use crate::libs::tdlib::{self, TdError, call};
use crate::modules::markup;
use crate::modules::message_body::{self, MessageBody};
use crate::modules::permissions::is_channel;
use crate::modules::store::SharedStore;

const PAGE_SIZE: i32 = 50;
const GRID_COLUMNS: u32 = 3;
const THUMB: i32 = 112;
const COVER: i32 = 40;
/// The tabs and two rows of pictures.
const MIN_HEIGHT: i32 = 300;
/// How far a wheel click moves the page.
const WHEEL_STEP: f64 = 60.0;

/// The shared media of a chat, one `searchChatMessages` filter per tab, paged from the newest.
pub struct SharedMedia {
    store: SharedStore,
    tabs: adw::ToggleGroup,
    on_tab: glib::SignalHandlerId,
    /// The group whose members have a tab.
    members_of: Option<Group>,
    people: Controller<MemberList>,
    /// The person whose groups have a tab.
    chats_of: Option<Source>,
    groups: ChatRows,
    chat_id: Option<i64>,
    tab: Tab,
    /// Bumped by every chat and tab change: answers of an older epoch are dropped.
    epoch: u64,
    /// Where the next page starts; `None` once the last page is loaded.
    cursor: Option<i64>,
    is_loading: bool,
    media: TypedGridView<MediaCell, gtk::NoSelection>,
    list: TypedListView<SharedRow, gtk::NoSelection>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Members,
    Media,
    Files,
    Links,
    Music,
    Voice,
    Groups,
    Similar,
}

impl Tab {
    const ALL: [Tab; 8] = [
        Tab::Members,
        Tab::Media,
        Tab::Files,
        Tab::Links,
        Tab::Music,
        Tab::Voice,
        Tab::Groups,
        Tab::Similar,
    ];

    fn name(self) -> &'static str {
        match self {
            Tab::Members => "members",
            Tab::Media => "media",
            Tab::Files => "files",
            Tab::Links => "links",
            Tab::Music => "music",
            Tab::Voice => "voice",
            Tab::Groups => "groups",
            Tab::Similar => "similar",
        }
    }

    fn label(self) -> String {
        match self {
            Tab::Members => gettext("Members"),
            Tab::Media => gettext("Media"),
            Tab::Files => gettext("Files"),
            Tab::Links => gettext("Links"),
            Tab::Music => gettext("Music"),
            Tab::Voice => gettext("Voice"),
            Tab::Groups => gettext("Groups"),
            Tab::Similar => gettext("Similar Channels"),
        }
    }

    /// Those that show the rows of `groups`.
    fn has_chats(self) -> bool {
        matches!(self, Tab::Groups | Tab::Similar)
    }

    /// `None` for the tabs that show people or chats, not messages.
    fn filter(self) -> Option<SearchMessagesFilter> {
        Some(match self {
            Tab::Members | Tab::Groups | Tab::Similar => return None,
            Tab::Media => SearchMessagesFilter::PhotoAndVideo,
            Tab::Files => SearchMessagesFilter::Document,
            Tab::Links => SearchMessagesFilter::Url,
            Tab::Music => SearchMessagesFilter::Audio,
            Tab::Voice => SearchMessagesFilter::VoiceNote,
        })
    }
}

#[derive(Debug)]
pub enum SharedMediaMsg {
    Open(i64),
    /// Whether the user may see the members of the group that was opened.
    Opened {
        epoch: u64,
        members_of: Option<Group>,
    },
    /// There are groups in common with the person that was opened, or channels like the one.
    HaveChats(Source),
    Close,
    Show(Tab),
    LoadMore,
    Loaded {
        epoch: u64,
        messages: Vec<Message>,
        next_from_message_id: i64,
    },
    Failed {
        epoch: u64,
        error: TdError,
    },
    OpenMedia(u32),
    OpenRow(u32),
}

#[derive(Debug)]
pub enum SharedMediaOutput {
    /// A member of the group.
    Person(i64),
    /// A group in common.
    Chat(i64),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for SharedMedia {
    type Init = SharedStore;
    type Input = SharedMediaMsg;
    type Output = SharedMediaOutput;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_vexpand: true,
            set_height_request: MIN_HEIGHT,
            add_controller = page_scroll(),

            #[local_ref]
            tabs -> adw::ToggleGroup {
                set_margin_start: 12,
                set_margin_end: 12,
                set_margin_top: 4,
                set_margin_bottom: 8,
            },

            #[local_ref]
            members -> gtk::Box {
                #[watch]
                set_visible: model.tab == Tab::Members,
            },

            #[local_ref]
            groups -> gtk::ScrolledWindow {
                #[watch]
                set_visible: model.tab.has_chats(),
            },

            gtk::ScrolledWindow {
                set_vexpand: true,
                set_hscrollbar_policy: gtk::PolicyType::Never,
                #[watch]
                set_visible: model.tab == Tab::Media,
                set_child: Some(&model.media.view),
                connect_edge_reached[sender] => move |_, edge| {
                    if edge == gtk::PositionType::Bottom {
                        sender.input(SharedMediaMsg::LoadMore);
                    }
                },
            },

            gtk::ScrolledWindow {
                set_vexpand: true,
                set_hscrollbar_policy: gtk::PolicyType::Never,
                #[watch]
                set_visible: model.tab != Tab::Media && model.tab.filter().is_some(),
                set_child: Some(&model.list.view),
                connect_edge_reached[sender] => move |_, edge| {
                    if edge == gtk::PositionType::Bottom {
                        sender.input(SharedMediaMsg::LoadMore);
                    }
                },
            },
        }
    }

    fn init(
        store: SharedStore,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let tabs = adw::ToggleGroup::new();
        fill_tabs(&tabs, false, None);
        let input = sender.input_sender().clone();
        let on_tab = tabs.connect_active_name_notify(move |tabs| {
            let name = tabs.active_name();
            let picked = Tab::ALL
                .into_iter()
                .find(|tab| Some(tab.name()) == name.as_deref());
            if let Some(tab) = picked {
                input.emit(SharedMediaMsg::Show(tab));
            }
        });
        let people = MemberList::builder()
            .launch(MemberListInit {
                store: store.clone(),
                filter: members::Filter::Everyone,
                is_picker: false,
                has_search: true,
            })
            .forward(sender.output_sender(), |output| match output {
                MemberListOutput::Person(id) => SharedMediaOutput::Person(id),
                MemberListOutput::Toast(text) => SharedMediaOutput::Toast(text),
            });

        let media = TypedGridView::<MediaCell, gtk::NoSelection>::new();
        media.view.set_min_columns(GRID_COLUMNS);
        media.view.set_max_columns(GRID_COLUMNS);
        media.view.set_single_click_activate(true);
        let input = sender.input_sender().clone();
        media
            .view
            .connect_activate(move |_, position| input.emit(SharedMediaMsg::OpenMedia(position)));

        let list = TypedListView::<SharedRow, gtk::NoSelection>::new();
        list.view.add_css_class("navigation-sidebar");
        list.view.set_single_click_activate(true);
        let input = sender.input_sender().clone();
        list.view
            .connect_activate(move |_, position| input.emit(SharedMediaMsg::OpenRow(position)));

        let model = SharedMedia {
            store: store.clone(),
            tabs: tabs.clone(),
            on_tab,
            members_of: None,
            people,
            chats_of: None,
            groups: ChatRows::new(&store, sender.output_sender()),
            chat_id: None,
            tab: Tab::Media,
            epoch: 0,
            cursor: None,
            is_loading: false,
            media,
            list,
        };
        let members = model.people.widget();
        let groups = &model.groups.root;
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: SharedMediaMsg, sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            SharedMediaMsg::Open(chat_id) => {
                self.chat_id = Some(chat_id);
                self.open(chat_id, &sender);
            }
            SharedMediaMsg::Opened { epoch, members_of } if epoch == self.epoch => {
                self.set_members(members_of);
                self.restart(&sender);
            }
            SharedMediaMsg::Opened { .. } => {}
            SharedMediaMsg::HaveChats(source) if self.chat_id == Some(source.chat_id()) => {
                self.chats_of = Some(source);
                self.show_tabs();
            }
            SharedMediaMsg::HaveChats(_) => {}
            SharedMediaMsg::Close => {
                self.chat_id = None;
                self.people.emit(MemberListMsg::Close);
                self.restart(&sender);
            }
            SharedMediaMsg::Show(tab) if tab != self.tab => {
                self.tab = tab;
                self.restart(&sender);
            }
            SharedMediaMsg::Show(_) => {}
            SharedMediaMsg::LoadMore => self.load_more(&sender),
            SharedMediaMsg::Loaded {
                epoch,
                messages,
                next_from_message_id,
            } if epoch == self.epoch => {
                self.is_loading = false;
                self.cursor = (next_from_message_id != 0).then_some(next_from_message_id);
                self.append(messages);
            }
            SharedMediaMsg::Loaded { .. } => {}
            SharedMediaMsg::Failed { epoch, error } if epoch == self.epoch => {
                self.is_loading = false;
                self.cursor = None;
                let _ = sender.output(SharedMediaOutput::Toast(error.to_string()));
            }
            SharedMediaMsg::Failed { .. } => {}
            SharedMediaMsg::OpenMedia(position) => self.open_media(position),
            SharedMediaMsg::OpenRow(position) => self.open_row(position),
        }
    }
}

/// A page that is taller than the window scrolls before the list on the way down, and after it
/// on the way up, as if both were one.
fn page_scroll() -> gtk::EventControllerScroll {
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    scroll.connect_scroll(|scroll, _, dy| {
        let Some(media) = scroll.widget().and_downcast::<gtk::Box>() else {
            return glib::Propagation::Proceed;
        };
        let page = media
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>();
        let (Some(page), Some(list)) = (page, shown_list(media.upcast_ref())) else {
            return glib::Propagation::Proceed;
        };

        let (page, list) = (page.vadjustment(), list.vadjustment());
        let end = page.upper() - page.page_size();
        let is_turn = if dy > 0.0 {
            page.value() < end
        } else {
            page.value() > 0.0 && list.value() <= 0.0
        };
        if !is_turn {
            return glib::Propagation::Proceed;
        }
        let step = match scroll.unit() {
            gdk::ScrollUnit::Surface => dy * touchpad::SPEED,
            _ => dy * WHEEL_STEP,
        };
        page.set_value(page.value() + step);
        glib::Propagation::Stop
    });
    scroll
}

fn shown_list(parent: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    std::iter::successors(parent.first_child(), gtk::Widget::next_sibling)
        .filter(gtk::Widget::is_mapped)
        .find_map(|child| match child.downcast::<gtk::ScrolledWindow>() {
            Ok(list) => Some(list),
            Err(child) => shown_list(&child),
        })
}

fn fill_tabs(group: &adw::ToggleGroup, has_members: bool, chats: Option<Source>) {
    group.remove_all();
    let tabs = Tab::ALL.into_iter().filter(|tab| match tab {
        Tab::Members => has_members,
        Tab::Groups => matches!(chats, Some(Source::GroupsWith(_))),
        Tab::Similar => matches!(chats, Some(Source::SimilarTo(_))),
        _ => true,
    });
    for tab in tabs {
        let toggle = adw::Toggle::builder()
            .name(tab.name())
            .label(tab.label())
            .build();
        group.add(toggle);
    }
}

impl SharedMedia {
    /// The members come first, so nothing loads until it is known whether they can be seen.
    fn open(&mut self, chat_id: i64, sender: &ComponentSender<Self>) {
        self.epoch += 1;
        self.media.clear();
        self.list.clear();
        let epoch = self.epoch;
        let group = {
            let store = self.store.borrow();
            let chat = store.chats.get(&chat_id);
            chat.and_then(|chat| Group::of(&store, chat))
                .filter(|group| !group.is_channel)
        };
        let Some(group) = group else {
            sender.input(SharedMediaMsg::Opened {
                epoch,
                members_of: None,
            });
            self.look_for_groups(chat_id, sender);
            self.look_for_similar(chat_id, sender);
            return;
        };
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let can_see = members::details(group)
                .await
                .is_ok_and(|details| details.can_get_members);
            sender.input(SharedMediaMsg::Opened {
                epoch,
                members_of: can_see.then_some(group),
            });
        });
    }

    fn set_members(&mut self, members_of: Option<Group>) {
        self.members_of = members_of;
        self.chats_of = None;
        self.tab = match (members_of, self.tab) {
            (Some(_), _) => Tab::Members,
            (None, Tab::Members | Tab::Groups | Tab::Similar) => Tab::Media,
            (None, tab) => tab,
        };
        self.show_tabs();
        self.people.emit(match members_of {
            Some(group) => MemberListMsg::Open(group),
            None => MemberListMsg::Close,
        });
    }

    fn show_tabs(&self) {
        self.tabs.block_signal(&self.on_tab);
        fill_tabs(&self.tabs, self.members_of.is_some(), self.chats_of);
        self.tabs.set_active_name(Some(self.tab.name()));
        self.tabs.unblock_signal(&self.on_tab);
    }

    /// The tab only comes when there is something in it. A private chat has its user's id.
    fn look_for_groups(&self, user_id: i64, sender: &ComponentSender<Self>) {
        if !self.store.borrow().users.contains_key(&user_id) {
            return;
        }
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let request = functions::get_user_full_info(user_id, tdlib::client_id());
            if let Ok(UserFullInfo::UserFullInfo(info)) = call(request).await
                && info.group_in_common_count > 0
            {
                sender.input(SharedMediaMsg::HaveChats(Source::GroupsWith(user_id)));
            }
        });
    }

    fn look_for_similar(&self, chat_id: i64, sender: &ComponentSender<Self>) {
        let store = self.store.borrow();
        if !store.chats.get(&chat_id).is_some_and(is_channel) {
            return;
        }
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let request =
                functions::get_chat_similar_chat_count(chat_id, false, tdlib::client_id());
            if let Ok(Count::Count(found)) = call(request).await
                && found.count > 0
            {
                sender.input(SharedMediaMsg::HaveChats(Source::SimilarTo(chat_id)));
            }
        });
    }

    /// Empties both lists and loads the first page of the shown tab, or nothing without a chat.
    fn restart(&mut self, sender: &ComponentSender<Self>) {
        self.epoch += 1;
        self.is_loading = false;
        self.cursor = self.chat_id.map(|_| 0);
        self.media.clear();
        self.list.clear();
        match self.chats_of.filter(|_| self.tab.has_chats()) {
            Some(source) => self.groups.open(source),
            None => self.load_more(sender),
        }
    }

    fn load_more(&mut self, sender: &ComponentSender<Self>) {
        let (Some(chat_id), Some(filter), Some(from_message_id), false) = (
            self.chat_id,
            self.tab.filter(),
            self.cursor,
            self.is_loading,
        ) else {
            return;
        };

        self.is_loading = true;
        let epoch = self.epoch;
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let found = call(functions::search_chat_messages(
                chat_id,
                None,
                String::new(),
                None,
                from_message_id,
                0,
                PAGE_SIZE,
                Some(filter),
                tdlib::client_id(),
            ))
            .await;
            match found {
                Ok(FoundChatMessages::FoundChatMessages(found)) => {
                    sender.input(SharedMediaMsg::Loaded {
                        epoch,
                        messages: found.messages,
                        next_from_message_id: found.next_from_message_id,
                    })
                }
                Err(error) => sender.input(SharedMediaMsg::Failed { epoch, error }),
            }
        });
    }

    fn append(&mut self, messages: Vec<Message>) {
        match self.tab {
            Tab::Media => self
                .media
                .extend_from_iter(messages.iter().filter_map(MediaCell::from_message)),
            tab => self.list.extend_from_iter(
                messages
                    .iter()
                    .filter_map(|message| SharedRow::from_message(tab, message)),
            ),
        }
    }

    fn open_media(&self, position: u32) {
        let (Some(chat_id), Some(item)) = (self.chat_id, self.media.get(position)) else {
            return;
        };
        let cell = item.borrow();
        viewer::present(
            &self.media.view,
            chat_id,
            cell.message_id,
            &cell.media,
            &cell.caption,
        );
    }

    fn open_row(&self, position: u32) {
        let Some(item) = self.list.get(position) else {
            return;
        };
        let row = item.borrow();
        if let Some(url) = &row.url {
            links::open(&self.list.view, url);
        } else if let Some(media) = &row.media {
            let origin = self.chat_id.map(|chat_id| Origin {
                chat_id,
                message_id: row.message_id,
                topic: None,
            });
            media::press_button(media, origin, &self.list.view);
        }
    }
}

fn caption_of(content: &MessageContent) -> String {
    MessageBody::of(content)
        .caption()
        .map(|caption| caption.text.clone())
        .unwrap_or_default()
}

/// A photo or video of the Media tab.
pub struct MediaCell {
    message_id: i64,
    media: Media,
    caption: String,
}

impl MediaCell {
    fn from_message(message: &Message) -> Option<Self> {
        Some(Self {
            message_id: message.id,
            media: media::media_of(&message.content)?,
            caption: caption_of(&message.content),
        })
    }
}

pub struct MediaCellWidgets {
    /// The message the recycled cell shows; late thumbnails for other messages are dropped.
    bound: Rc<Cell<i64>>,
    watch: Option<Watch>,
}

impl RelmGridItem for MediaCell {
    type Root = gtk::Picture;
    type Widgets = MediaCellWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Picture, MediaCellWidgets) {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .width_request(THUMB)
            .height_request(THUMB)
            .overflow(gtk::Overflow::Hidden)
            .build();
        picture.add_css_class("shared-thumb");
        let widgets = MediaCellWidgets {
            bound: Rc::new(Cell::new(0)),
            watch: None,
        };
        (picture, widgets)
    }

    fn bind(&mut self, widgets: &mut MediaCellWidgets, picture: &mut gtk::Picture) {
        widgets.bound.set(self.message_id);
        name_tag::set(picture, viewer::picture_name(self.message_id));
        widgets.watch = self
            .media
            .image
            .as_ref()
            .map(|image| downloads::watch(image, |_| {}));
        show_thumbnail(picture, &widgets.bound, self.message_id, &self.media);
    }

    fn unbind(&mut self, widgets: &mut MediaCellWidgets, _picture: &mut gtk::Picture) {
        widgets.bound.set(0);
        widgets.watch = None;
    }
}

/// The picture of the file, or its minithumbnail until the picture is decoded.
fn show_thumbnail(picture: &gtk::Picture, bound: &Rc<Cell<i64>>, message_id: i64, media: &Media) {
    let size = (THUMB, THUMB);
    let show = {
        let (picture, bound) = (picture.clone(), bound.clone());
        move |texture: &gdk::Paintable| {
            if bound.get() == message_id {
                picture.set_paintable(Some(texture));
            }
        }
    };

    if let Some(image) = media.image.as_ref().filter(|_| !media.is_hidden) {
        let (retry, show) = (image.clone(), show.clone());
        let cached = media::texture(image, size, picture, move || {
            if let Some(texture) = media::ready_texture(&retry, size) {
                show(&texture);
            }
        });
        if let Some(texture) = cached {
            picture.set_paintable(Some(&texture));
            return;
        }
    }
    let Some(bytes) = &media.mini else {
        return;
    };
    let (mini_picture, mini_bytes) = (picture.clone(), bytes.clone());
    let cached = media::mini_texture(bytes, size, move || {
        if mini_picture.paintable().is_some() {
            return;
        }
        if let Some(texture) = media::mini_texture(&mini_bytes, size, || {}) {
            mini_picture.set_paintable(Some(&texture));
        }
    });
    if let Some(texture) = cached {
        picture.set_paintable(Some(&texture));
    }
}

/// A file, voice note or link of the list tabs.
pub struct SharedRow {
    message_id: i64,
    icon: &'static str,
    title: String,
    detail: String,
    media: Option<Media>,
    url: Option<String>,
}

impl SharedRow {
    fn from_message(tab: Tab, message: &Message) -> Option<Self> {
        let date = format::format_day(message.date);
        match tab {
            Tab::Members | Tab::Media | Tab::Groups | Tab::Similar => None,
            Tab::Links => {
                let MessageBody::Text(text) = MessageBody::of(&message.content) else {
                    return None;
                };
                let url = markup::first_link(&text)?;
                Some(Self {
                    message_id: message.id,
                    icon: "insert-link-symbolic",
                    title: message_body::snippet(&url),
                    detail: date,
                    media: None,
                    url: Some(url),
                })
            }
            Tab::Files | Tab::Music | Tab::Voice => {
                let media = media::media_of(&message.content)?;
                let (icon, title) = match tab {
                    Tab::Music => ("ggram-playlist-symbolic", media.title.clone()),
                    Tab::Voice => ("ggram-mic-symbolic", media.title.clone()),
                    _ => ("text-x-generic-symbolic", media.title.clone()),
                };
                Some(Self {
                    message_id: message.id,
                    icon,
                    title,
                    detail: format!("{}, {date}", media.detail),
                    media: Some(media),
                    url: None,
                })
            }
        }
    }
}

pub struct SharedRowWidgets {
    icon: gtk::Image,
    cover: Cover,
    title: gtk::Label,
    detail: gtk::Label,
}

impl RelmListItem for SharedRow {
    type Root = gtk::Box;
    type Widgets = SharedRowWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, SharedRowWidgets) {
        let cover = Cover::new(COVER);
        let cover_root = &cover.root;
        relm4::view! {
            root = gtk::Box {
                set_spacing: 12,
                set_margin_all: 8,

                #[name = "icon"]
                gtk::Image {
                    set_pixel_size: 24,
                    set_valign: gtk::Align::Center,
                },

                append: cover_root,

                gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_valign: gtk::Align::Center,
                    set_hexpand: true,

                    #[name = "title"]
                    gtk::Label {
                        set_xalign: 0.0,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                    },

                    #[name = "detail"]
                    gtk::Label {
                        add_css_class: "caption",
                        add_css_class: "dim-label",
                        set_xalign: 0.0,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                    },
                },
            }
        }

        (
            root,
            SharedRowWidgets {
                icon,
                cover,
                title,
                detail,
            },
        )
    }

    fn bind(&mut self, widgets: &mut SharedRowWidgets, _root: &mut gtk::Box) {
        let song = self
            .media
            .as_ref()
            .filter(|media| media.kind == MediaKind::Audio);
        let image = song.and_then(|song| song.image.as_ref());
        widgets.icon.set_icon_name(Some(self.icon));
        widgets.icon.set_visible(song.is_none());
        widgets.cover.root.set_visible(song.is_some());
        if let Some(song) = song {
            let cover = widgets.cover.clone();
            let on_found = move || cover.set_icon(None);
            let has_cover = widgets.cover.show_song(image, Some(&song.file), on_found);
            // The place of a song without a cover, so all titles begin on one line.
            widgets.cover.set_icon((!has_cover).then_some(self.icon));
        }
        widgets.title.set_label(&self.title);
        widgets.detail.set_label(&self.detail);
    }
}
