use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::typed_view::list::{RelmListItem, TypedListView};
use relm4::{Component, ComponentParts, ComponentSender, RelmWidgetExt, gtk};
use tdlib_rs::enums::ChatMemberStatus;
use tdlib_rs::functions;
use tdlib_rs::types::ChatMember;

use super::load::{self, Filter, Page};
use super::rights::{self, Powers};
use super::{Group, add, admin, own_place, restrict};
use crate::components::chat_tile::{ChatTile, ChatTileData, TileLayout, skeleton_rows};
use crate::components::widgets::{
    IdAction, MenuEntry, add_context_menu, confirm, fill_menu, id_actions, leave_search,
};
use crate::features::contacts;
use crate::libs::tdlib::{TdError, call, client_id};
use crate::modules::store::SharedStore;

const AVATAR: i32 = 40;

const ACTIONS: &[IdAction<MemberListMsg>] = &[
    IdAction {
        name: "promote",
        msg: MemberListMsg::EditRights,
    },
    IdAction {
        name: "restrict",
        msg: MemberListMsg::Restrict,
    },
    IdAction {
        name: "unban",
        msg: MemberListMsg::Unban,
    },
    IdAction {
        name: "delete",
        msg: MemberListMsg::AskRemove,
    },
];

pub struct MemberListInit {
    pub store: SharedStore,
    pub filter: Filter,
    /// A click picks a member instead of opening them, and there is no menu.
    pub is_picker: bool,
    pub has_search: bool,
}

pub struct MemberList {
    store: SharedStore,
    group: Option<Group>,
    filter: Filter,
    is_picker: bool,
    has_search: bool,
    query: String,
    /// Bumped by every change of the group or the query: late answers are dropped.
    epoch: u64,
    next_offset: Option<i32>,
    is_loading: bool,
    can_add: bool,
    add_label: gtk::Label,
    rows: TypedListView<Row, gtk::NoSelection>,
}

#[derive(Debug)]
pub enum MemberListMsg {
    Open(Group),
    Close,
    /// Something about the members changed.
    Reload,
    Search(String),
    LoadMore,
    Loaded {
        epoch: u64,
        page: Result<Page, TdError>,
    },
    Activate(u32),
    Add,
    EditRights(i64),
    Restrict(i64),
    AskRemove(i64),
    Remove(i64),
    Unban(i64),
    /// The member is no longer one of this list.
    Gone(i64),
    Toast(String),
}

#[derive(Debug)]
pub enum MemberListOutput {
    /// The user or chat that was clicked.
    Person(i64),
    Toast(String),
}

#[relm4::component(pub)]
impl Component for MemberList {
    type Init = MemberListInit;
    type Input = MemberListMsg;
    type Output = MemberListOutput;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_vexpand: true,

            #[name = "search"]
            gtk::SearchEntry {
                set_placeholder_text: Some(&gettext("Search")),
                set_margin_start: 12,
                set_margin_end: 12,
                set_margin_bottom: 6,
                set_visible: model.has_search,
                connect_stop_search: leave_search,
                connect_search_changed[sender] => move |entry| {
                    sender.input(MemberListMsg::Search(entry.text().trim().to_owned()));
                },
            },

            gtk::Button {
                add_css_class: "flat",
                add_css_class: "member-add",
                #[watch]
                set_visible: model.can_add,
                set_child: Some(&add_content),
                connect_clicked => MemberListMsg::Add,
            },

            #[name = "stack"]
            gtk::Stack {
                set_vexpand: true,

                add_named[Some("loading")] = &skeleton_rows() -> gtk::Box {},

                add_named[Some("list")] = &gtk::ScrolledWindow {
                    set_hscrollbar_policy: gtk::PolicyType::Never,
                    set_child: Some(&model.rows.view),
                    connect_edge_reached[sender] => move |_, edge| {
                        if edge == gtk::PositionType::Bottom {
                            sender.input(MemberListMsg::LoadMore);
                        }
                    },
                },

                #[name = "empty"]
                add_named[Some("empty")] = &gtk::Label {
                    add_css_class: "dim-label",
                    set_wrap: true,
                    set_justify: gtk::Justification::Center,
                    set_margin_all: 24,
                    set_valign: gtk::Align::Start,
                },

                #[watch]
                set_visible_child_name: model.page_name(),
            },
        }
    }

    fn init(
        init: MemberListInit,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let rows = TypedListView::<Row, gtk::NoSelection>::new();
        rows.view.add_css_class("navigation-sidebar");
        rows.view.add_css_class("member-list");
        rows.view.set_single_click_activate(true);
        let input = sender.input_sender().clone();
        rows.view
            .connect_activate(move |_, position| input.emit(MemberListMsg::Activate(position)));
        let input = sender.input_sender().clone();
        let actions = id_actions(ACTIONS, move |msg| input.emit(msg));
        root.insert_action_group("member", Some(&actions));

        let (add_content, add_label) =
            contacts::action_content("ggram-person-add-symbolic", "", AVATAR);
        let model = MemberList {
            store: init.store,
            group: None,
            filter: init.filter,
            is_picker: init.is_picker,
            has_search: init.has_search,
            query: String::new(),
            epoch: 0,
            next_offset: None,
            is_loading: false,
            can_add: false,
            add_label,
            rows,
        };
        let widgets = view_output!();
        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: MemberListMsg,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            MemberListMsg::Open(group) => {
                self.group = Some(group);
                self.add_label.set_label(&self.add_text());
                self.query.clear();
                widgets.search.set_text("");
                self.can_add = self.filter == Filter::Everyone
                    && !self.is_picker
                    && own_place(&self.store.borrow(), group).is_some_and(|(own, everyone)| {
                        rights::can_invite(&own, &everyone, group.is_channel)
                    });
                self.restart(&sender);
            }
            MemberListMsg::Close => {
                self.group = None;
                self.can_add = false;
                self.restart(&sender);
            }
            MemberListMsg::Reload => self.restart(&sender),
            MemberListMsg::Search(query) if query != self.query => {
                self.query = query;
                self.restart(&sender);
            }
            MemberListMsg::Search(_) => {}
            MemberListMsg::LoadMore => self.load_more(&sender),
            MemberListMsg::Loaded { epoch, page } if epoch == self.epoch => {
                self.is_loading = false;
                match page {
                    Ok(page) => {
                        self.next_offset = page.next_offset;
                        self.append(page.members);
                    }
                    Err(error) => {
                        self.next_offset = None;
                        let _ = sender.output(MemberListOutput::Toast(error.to_string()));
                    }
                }
            }
            MemberListMsg::Loaded { .. } => {}
            MemberListMsg::Activate(position) => self.activate(position, &sender),
            MemberListMsg::Add => {
                if let Some(group) = self.group {
                    let sender = sender.clone();
                    add::present(root, &self.store, group, move |text| {
                        if let Some(text) = text {
                            sender.input(MemberListMsg::Toast(text));
                        }
                        sender.input(MemberListMsg::Reload);
                    });
                }
            }
            MemberListMsg::EditRights(id) => self.with_member(id, |group, member| {
                let sender = sender.clone();
                admin::present(root, &self.store, group, member, move || {
                    sender.input(MemberListMsg::Reload);
                });
            }),
            MemberListMsg::Restrict(id) => self.with_member(id, |group, member| {
                let sender = sender.clone();
                restrict::present(root, &self.store, group, member, move || {
                    sender.input(MemberListMsg::Reload);
                });
            }),
            MemberListMsg::AskRemove(id) => self.ask_remove(id, root, &sender),
            MemberListMsg::Remove(id) => self.remove(id, &sender),
            MemberListMsg::Unban(id) => self.set_status(id, ChatMemberStatus::Left, &sender),
            MemberListMsg::Gone(id) => self.drop_row(id),
            MemberListMsg::Toast(text) => {
                let _ = sender.output(MemberListOutput::Toast(text));
            }
        }
        widgets.empty.set_label(&self.empty_text());
        self.update_view(widgets, sender);
    }
}

impl MemberList {
    fn restart(&mut self, sender: &ComponentSender<Self>) {
        self.epoch += 1;
        self.is_loading = false;
        self.next_offset = self.group.map(|_| 0);
        self.rows.clear();
        self.load_more(sender);
    }

    fn load_more(&mut self, sender: &ComponentSender<Self>) {
        let (Some(group), Some(offset), false) = (self.group, self.next_offset, self.is_loading)
        else {
            return;
        };
        self.is_loading = true;
        let (epoch, filter, query) = (self.epoch, self.filter, self.query.clone());
        let (store, sender) = (self.store.clone(), sender.clone());
        relm4::spawn_local(async move {
            let page = load::page(group, filter, query, offset).await;
            if let Ok(page) = &page {
                load::know_people(&store, &page.members).await;
            }
            sender.input(MemberListMsg::Loaded { epoch, page });
        });
    }

    fn append(&mut self, members: Vec<ChatMember>) {
        let Some(group) = self.group else {
            return;
        };
        let own = own_place(&self.store.borrow(), group).map(|(own, _)| own);
        // Telegram searches a supergroup itself, not its administrators or a basic group.
        let query = match (group.is_basic(), self.filter) {
            (false, Filter::Everyone | Filter::Restricted | Filter::Removed) => String::new(),
            _ => self.query.to_lowercase(),
        };
        let rows: Vec<Row> = members
            .into_iter()
            .filter_map(|member| self.row(group, own.as_ref(), member))
            .filter(|row| row.tile.title.to_lowercase().contains(&query))
            .collect();
        self.rows.extend_from_iter(rows);
    }

    fn row(&self, group: Group, own: Option<&ChatMemberStatus>, member: ChatMember) -> Option<Row> {
        let id = load::id_of(&member.member_id);
        let mut tile = load::tile(&self.store, id)?;
        if let Some(line) = self.history_of(&member) {
            tile.subtitle = line;
            tile.is_online = false;
        }
        let powers = match own {
            Some(own) if !self.is_picker => Powers::over(group, own, &member.status),
            _ => Powers::default(),
        };
        Some(Row {
            id,
            tile,
            role: role(&member),
            entries: menu_entries(id, powers),
            powers,
            member,
        })
    }

    /// Who made the member an administrator, or took their rights away.
    fn history_of(&self, member: &ChatMember) -> Option<String> {
        let template = match (self.filter, &member.status) {
            (Filter::Administrators, ChatMemberStatus::Administrator(_)) => {
                gettext("promoted by {name}")
            }
            (Filter::Restricted, _) => gettext("restricted by {name}"),
            (Filter::Removed, _) => gettext("removed by {name}"),
            _ => return None,
        };
        let by = load::sender_of(member.inviter_user_id);
        let name = self.store.borrow().sender_name(&by);
        (!name.is_empty()).then(|| template.replace("{name}", &name))
    }

    fn activate(&self, position: u32, sender: &ComponentSender<Self>) {
        let Some(row) = self.rows.get(position) else {
            return;
        };
        let row = row.borrow();
        let msg = match self.filter {
            Filter::Administrators if row.powers.can_edit_rights => {
                MemberListMsg::EditRights(row.id)
            }
            Filter::Restricted if row.powers.can_restrict => MemberListMsg::Restrict(row.id),
            _ => {
                let _ = sender.output(MemberListOutput::Person(row.id));
                return;
            }
        };
        sender.input(msg);
    }

    fn position_of(&self, id: i64) -> Option<u32> {
        self.rows.find(|row| row.id == id)
    }

    fn with_member(&self, id: i64, run: impl FnOnce(Group, &ChatMember)) {
        let row = self
            .position_of(id)
            .and_then(|position| self.rows.get(position));
        if let (Some(group), Some(row)) = (self.group, row) {
            run(group, &row.borrow().member);
        }
    }

    fn ask_remove(&self, id: i64, root: &gtk::Box, sender: &ComponentSender<Self>) {
        let Some(group) = self.group else {
            return;
        };
        let name = self.store.borrow().sender_name(&load::sender_of(id));
        let body = if group.is_channel {
            gettext("Remove {name} from the channel?")
        } else {
            gettext("Remove {name} from the group?")
        };
        let sender = sender.clone();
        confirm(
            root,
            &gettext("Remove User"),
            &body.replace("{name}", &name),
            &gettext("_Remove"),
            move || sender.input(MemberListMsg::Remove(id)),
        );
    }

    fn remove(&self, id: i64, sender: &ComponentSender<Self>) {
        let Some(group) = self.group else {
            return;
        };
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let request = functions::ban_chat_member(
                group.chat_id,
                load::sender_of(id),
                0,
                false,
                client_id(),
            );
            sender.input(match call(request).await {
                Ok(()) => MemberListMsg::Gone(id),
                Err(error) => MemberListMsg::Toast(error.to_string()),
            });
        });
    }

    fn set_status(&self, id: i64, status: ChatMemberStatus, sender: &ComponentSender<Self>) {
        let Some(group) = self.group else {
            return;
        };
        let sender = sender.clone();
        relm4::spawn_local(async move {
            let request = functions::set_chat_member_status(
                group.chat_id,
                load::sender_of(id),
                status,
                client_id(),
            );
            sender.input(match call(request).await {
                Ok(()) => MemberListMsg::Gone(id),
                Err(error) => MemberListMsg::Toast(error.to_string()),
            });
        });
    }

    fn drop_row(&mut self, id: i64) {
        if let Some(position) = self.position_of(id) {
            self.rows.remove(position);
        }
    }

    fn page_name(&self) -> &'static str {
        match (self.rows.is_empty(), self.is_loading) {
            (true, true) => "loading",
            (true, false) => "empty",
            (false, _) => "list",
        }
    }

    fn empty_text(&self) -> String {
        if !self.query.is_empty() {
            return gettext("No results");
        }
        match (
            self.filter,
            self.group.is_some_and(|group| group.is_channel),
        ) {
            (Filter::Removed, true) => {
                gettext("Users removed from the channel by admins can't rejoin via invite links.")
            }
            (Filter::Removed, false) => {
                gettext("Users removed from the group by admins can't rejoin via invite links.")
            }
            _ => String::new(),
        }
    }

    fn add_text(&self) -> String {
        if self.group.is_some_and(|group| group.is_channel) {
            gettext("Add Subscribers")
        } else {
            gettext("Add Members")
        }
    }
}

fn role(member: &ChatMember) -> Option<String> {
    let own_words = (!member.tag.is_empty()).then(|| member.tag.clone());
    match &member.status {
        ChatMemberStatus::Creator(_) => own_words.or_else(|| Some(gettext("owner"))),
        ChatMemberStatus::Administrator(_) => own_words.or_else(|| Some(gettext("admin"))),
        _ => own_words,
    }
}

fn menu_entries(id: i64, powers: Powers) -> Vec<MenuEntry> {
    let entry = |is_shown: bool, label: String, action| {
        is_shown.then_some(MenuEntry {
            label,
            action,
            target: Some(id.into()),
        })
    };
    [
        entry(
            powers.can_promote,
            gettext("Promote to Admin…"),
            "member.promote",
        ),
        entry(
            powers.can_edit_rights,
            gettext("Edit Admin Rights…"),
            "member.promote",
        ),
        entry(powers.can_restrict, gettext("Restrict…"), "member.restrict"),
        entry(powers.can_unban, gettext("Unban"), "member.unban"),
        entry(powers.can_remove, gettext("Remove"), "member.delete"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

struct Row {
    id: i64,
    tile: ChatTileData,
    role: Option<String>,
    entries: Vec<MenuEntry>,
    powers: Powers,
    member: ChatMember,
}

struct RowWidgets {
    tile: ChatTile,
    role: gtk::Label,
    menu: gio::Menu,
}

impl RelmListItem for Row {
    type Root = gtk::Box;
    type Widgets = RowWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, RowWidgets) {
        let tile = ChatTile::new(TileLayout {
            avatar_size: AVATAR,
            row_spacing: 2,
            has_subtitle: true,
            is_heading: true,
            has_online_dot: true,
        });
        tile.root.set_hexpand(true);
        let role = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        tile.add_title_end(&role);
        let menu = gio::Menu::new();
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.append(&tile.root);
        add_context_menu(&root, &menu);
        (root, RowWidgets { tile, role, menu })
    }

    fn bind(&mut self, widgets: &mut RowWidgets, _root: &mut gtk::Box) {
        widgets.tile.bind(&self.tile);
        widgets
            .role
            .set_label(self.role.as_deref().unwrap_or_default());
        fill_menu(&widgets.menu, &self.entries);
    }
}
