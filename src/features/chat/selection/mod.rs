//! Selection mode of a chat: the bar in place of the message box, and the "Select" message menu entry.

use gettextrs::{gettext, ngettext};

use relm4::gtk::prelude::*;
use relm4::{Component, ComponentParts, ComponentSender, gtk};

use crate::components::widgets::{MenuEntry, icon_button};

/// What the bar shows and enables for the picked messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub count: usize,
    /// Not empty, and every picked message may be forwarded.
    pub can_forward: bool,
    pub can_copy: bool,
}

/// `is_picture`: only this one of its album.
pub fn menu_entry(message_id: i64, is_picture: bool) -> MenuEntry {
    MenuEntry {
        label: gettext("Select"),
        action: if is_picture {
            "msg.select-picture"
        } else {
            "msg.select"
        },
        target: Some(message_id.into()),
    }
}

#[derive(Debug)]
pub enum SelectionMsg {
    /// `None` ends the selection.
    Set(Option<Summary>),
}

#[derive(Debug)]
pub enum SelectionOutput {
    Cancel,
    Forward,
    Copy,
    Delete,
}

pub struct SelectionBar {
    summary: Option<Summary>,
}

impl SelectionBar {
    fn title(&self) -> String {
        let count = self.summary.map_or(0, |summary| summary.count);
        if count == 0 {
            return gettext("Select Messages");
        }
        ngettext("{count} Selected", "{count} Selected", count as u32)
            .replace("{count}", &count.to_string())
    }

    fn has_picks(&self) -> bool {
        self.summary.is_some_and(|summary| summary.count > 0)
    }
}

#[relm4::component(pub)]
impl Component for SelectionBar {
    type Init = ();
    type Input = SelectionMsg;
    type Output = SelectionOutput;
    type CommandOutput = ();

    view! {
        gtk::CenterBox {
            add_css_class: "selection-bar",
            set_margin_start: 16,
            set_margin_end: 16,
            set_margin_top: 8,
            set_margin_bottom: 16,

            #[wrap(Some)]
            set_start_widget = &icon_button("ggram-delete-symbolic", &gettext("Delete")) -> gtk::Button {
                #[watch]
                set_sensitive: model.has_picks(),
                connect_clicked[sender] => move |_| {
                    let _ = sender.output(SelectionOutput::Delete);
                },
            },

            #[wrap(Some)]
            set_center_widget = &gtk::Label {
                add_css_class: "heading",
                #[watch]
                set_label: &model.title(),
            },

            #[wrap(Some)]
            set_end_widget = &gtk::Box {
                set_spacing: 8,

                append = &icon_button("ggram-copy-symbolic", &gettext("Copy")) -> gtk::Button {
                    #[watch]
                    set_sensitive: model.summary.is_some_and(|summary| summary.can_copy),
                    connect_clicked[sender] => move |_| {
                        let _ = sender.output(SelectionOutput::Copy);
                    },
                },

                append = &icon_button("ggram-forward-symbolic", &gettext("Forward")) -> gtk::Button {
                    #[watch]
                    set_sensitive: model.summary.is_some_and(|summary| summary.can_forward),
                    connect_clicked[sender] => move |_| {
                        let _ = sender.output(SelectionOutput::Forward);
                    },
                },
            },
        }
    }

    fn init(_init: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let model = SelectionBar { summary: None };
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: SelectionMsg, _sender: ComponentSender<Self>, _root: &Self::Root) {
        match msg {
            SelectionMsg::Set(summary) => self.summary = summary,
        }
    }
}
