//! Which events the log shows, and whose.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use tdlib_rs::types::ChatEventLogFilters;

use crate::features::members::{self, Frame, Group, load};

struct Kind {
    label: fn(Group) -> String,
    pick: fn(&mut ChatEventLogFilters),
}

struct Section {
    title: fn(Group) -> String,
    kinds: &'static [Kind],
}

const SECTIONS: &[Section] = &[
    Section {
        title: |_| gettext("Members and Admins"),
        kinds: &[
            Kind {
                label: |_| gettext("New Restrictions"),
                pick: |filters| filters.member_restrictions = true,
            },
            Kind {
                label: |_| gettext("Admin Rights"),
                pick: |filters| {
                    filters.member_promotions = true;
                    filters.member_tag_changes = true;
                },
            },
            Kind {
                label: |_| gettext("New Members"),
                pick: |filters| {
                    filters.member_joins = true;
                    filters.member_invites = true;
                    filters.subscription_extensions = true;
                },
            },
            Kind {
                label: |_| gettext("Members Leaving"),
                pick: |filters| filters.member_leaves = true,
            },
        ],
    },
    Section {
        title: |group| {
            if group.is_channel {
                gettext("Channel Settings")
            } else {
                gettext("Group Settings")
            }
        },
        kinds: &[
            Kind {
                label: |group| {
                    if group.is_channel {
                        gettext("Channel Info")
                    } else {
                        gettext("Group Info")
                    }
                },
                pick: |filters| {
                    filters.info_changes = true;
                    filters.setting_changes = true;
                    filters.forum_changes = true;
                },
            },
            Kind {
                label: |_| gettext("Invite Links"),
                pick: |filters| filters.invite_link_changes = true,
            },
            Kind {
                label: |_| gettext("Video Chats"),
                pick: |filters| filters.video_chat_changes = true,
            },
        ],
    },
    Section {
        title: |_| gettext("Messages"),
        kinds: &[
            Kind {
                label: |_| gettext("Deleted Messages"),
                pick: |filters| filters.message_deletions = true,
            },
            Kind {
                label: |_| gettext("Edited Messages"),
                pick: |filters| filters.message_edits = true,
            },
            Kind {
                label: |_| gettext("Pinned Messages"),
                pick: |filters| filters.message_pins = true,
            },
        ],
    },
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// The kinds switched off, by their place in the page.
    hidden: Vec<usize>,
    /// Empty for the actions of all administrators.
    pub admins: Vec<i64>,
}

impl Choice {
    pub fn is_everything(&self) -> bool {
        self.hidden.is_empty() && self.admins.is_empty()
    }

    /// Telegram takes "nothing picked" for "everything".
    pub fn is_nothing(&self) -> bool {
        self.hidden.len() == kinds().count()
    }

    pub fn filters(&self) -> Option<ChatEventLogFilters> {
        if self.hidden.is_empty() {
            return None;
        }
        let mut filters = ChatEventLogFilters::default();
        for (place, kind) in kinds().enumerate() {
            if !self.hidden.contains(&place) {
                (kind.pick)(&mut filters);
            }
        }
        Some(filters)
    }
}

fn kinds() -> impl Iterator<Item = &'static Kind> {
    SECTIONS.iter().flat_map(|section| section.kinds)
}

/// `on_left` gets the choice when the user goes back to the log.
pub fn open(frame: &Frame, choice: &Choice, on_left: impl Fn(Choice) + 'static) {
    let page = adw::PreferencesPage::new();
    let picked = Rc::new(RefCell::new(choice.clone()));
    let mut place = 0;
    for section in SECTIONS {
        let group = adw::PreferencesGroup::builder()
            .title((section.title)(frame.group))
            .build();
        for kind in section.kinds {
            let row = adw::SwitchRow::builder()
                .title((kind.label)(frame.group))
                .active(!choice.hidden.contains(&place))
                .build();
            let (picked, own) = (picked.clone(), place);
            row.connect_active_notify(move |row| {
                let hidden = &mut picked.borrow_mut().hidden;
                hidden.retain(|place| *place != own);
                if !row.is_active() {
                    hidden.push(own);
                }
            });
            group.add(&row);
            place += 1;
        }
        page.add(&group);
    }

    let admins = adw::PreferencesGroup::builder()
        .title(gettext("Admins"))
        .visible(false)
        .build();
    page.add(&admins);
    fill_admins(frame.clone(), admins, picked.clone());

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let page = adw::NavigationPage::new(&view, &gettext("Filter"));
    page.connect_hidden(move |_| on_left(picked.borrow().clone()));
    frame.push(&page);
}

fn fill_admins(frame: Frame, group: adw::PreferencesGroup, picked: Rc<RefCell<Choice>>) {
    relm4::spawn_local(async move {
        let filter = members::Filter::Administrators;
        let Ok(found) = load::page(frame.group, filter, String::new(), 0).await else {
            return;
        };
        load::know_people(&frame.store, &found.members).await;
        let ids: Vec<i64> = found
            .members
            .iter()
            .map(|member| members::id_of(&member.member_id))
            .collect();
        let all = adw::SwitchRow::builder()
            .title(gettext("All Admins"))
            .active(picked.borrow().admins.is_empty())
            .build();
        group.add(&all);

        let rows: Rc<Vec<(i64, adw::SwitchRow)>> = Rc::new(
            ids.iter()
                .map(|id| {
                    let is_on = {
                        let picked = picked.borrow();
                        picked.admins.is_empty() || picked.admins.contains(id)
                    };
                    let row = adw::SwitchRow::builder()
                        .title(frame.name_of(*id))
                        .use_markup(false)
                        .active(is_on)
                        .build();
                    (*id, row)
                })
                .collect(),
        );
        // One switch moves the others, which must not answer.
        let is_moving = Rc::new(Cell::new(false));
        for (_, row) in rows.iter() {
            let (rows, all) = (Rc::downgrade(&rows), all.downgrade());
            let (picked, is_moving) = (picked.clone(), is_moving.clone());
            row.connect_active_notify(move |_| {
                let (Some(rows), Some(all)) = (rows.upgrade(), all.upgrade()) else {
                    return;
                };
                if is_moving.get() {
                    return;
                }
                let on: Vec<i64> = rows
                    .iter()
                    .filter(|(_, row)| row.is_active())
                    .map(|(id, _)| *id)
                    .collect();
                let is_all = on.len() == rows.len();
                picked.borrow_mut().admins = if is_all { Vec::new() } else { on };
                is_moving.set(true);
                all.set_active(is_all);
                is_moving.set(false);
            });
            group.add(row);
        }
        all.connect_active_notify(move |all| {
            if is_moving.replace(true) {
                return;
            }
            for (_, row) in rows.iter() {
                row.set_active(all.is_active());
            }
            is_moving.set(false);
            picked.borrow_mut().admins.clear();
        });
        group.set_visible(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_kinds_need_no_filter() {
        assert_eq!(Choice::default().filters(), None);
    }

    #[test]
    fn a_hidden_kind_leaves_the_others() {
        let choice = Choice {
            hidden: vec![0],
            admins: Vec::new(),
        };
        let filters = choice.filters().unwrap();
        assert!(!filters.member_restrictions);
        assert!(filters.member_promotions && filters.message_pins && filters.info_changes);
        assert!(!choice.is_nothing() && !choice.is_everything());
    }
}
