//! A graph with its title on a page. Telegram sends some graphs only when they are asked for,
//! and the hours of a day too.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use tdlib_rs::enums::StatisticalGraph;
use tdlib_rs::functions;

use super::chart::Chart;
use super::graph::{Graph, Kind};
use super::scale::Window;
use crate::libs::tdlib::{call, client_id};

pub(super) struct Section {
    title: String,
    kind: Kind,
    graph: StatisticalGraph,
}

struct Shown {
    title: String,
    kind: Kind,
    chat_id: i64,
    group: adw::PreferencesGroup,
    stack: gtk::Stack,
    error: gtk::Label,
    chart: Rc<Chart>,
    zoom_out: gtk::Button,
    /// The days, while the hours of one of them show.
    days: RefCell<Option<(Rc<Graph>, Window)>>,
}

impl Section {
    pub fn new(title: String, kind: Kind, graph: &StatisticalGraph) -> Self {
        Self {
            title,
            kind,
            graph: graph.clone(),
        }
    }

    pub fn add_to(self, page: &adw::PreferencesPage, chat_id: i64) {
        let chart = Chart::new();
        let zoom_out = gtk::Button::builder()
            .label(gettext("Zoom Out"))
            .css_classes(["flat", "chart-zoom-out"])
            .visible(false)
            .build();
        let suffix = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        suffix.append(&zoom_out);
        suffix.append(&chart.period);
        let error = gtk::Label::builder()
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let spinner = adw::Spinner::builder()
            .width_request(24)
            .height_request(24)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let stack = gtk::Stack::builder()
            .css_classes(["card", "chart-card"])
            .build();
        stack.add_named(&spinner, Some("loading"));
        stack.add_named(&chart.root, Some("chart"));
        stack.add_named(&error, Some("error"));
        let group = adw::PreferencesGroup::builder()
            .title(&self.title)
            .header_suffix(&suffix)
            .build();
        group.add(&stack);
        page.add(&group);

        let shown = Rc::new(Shown {
            title: self.title,
            kind: self.kind,
            chat_id,
            group,
            stack,
            error,
            chart,
            zoom_out,
            days: RefCell::default(),
        });
        let weak = Rc::downgrade(&shown);
        shown.zoom_out.connect_clicked(move |_| {
            if let Some(shown) = weak.upgrade() {
                shown.zoom_out();
            }
        });
        shown.show(&self.graph);
        if let StatisticalGraph::Async(it) = self.graph {
            let token = it.token;
            let asked = shown.clone();
            relm4::spawn_local(async move {
                let request = functions::get_statistical_graph(chat_id, token, 0, client_id());
                match call(request).await {
                    Ok(graph) => asked.show(&graph),
                    Err(error) => asked.fail(&error.to_string()),
                }
            });
        }
        // The page is what keeps the graph alive.
        let owned = RefCell::new(Some(shown.clone()));
        shown.group.connect_destroy(move |_| drop(owned.take()));
    }
}

impl Shown {
    fn show(self: &Rc<Self>, graph: &StatisticalGraph) {
        match graph {
            StatisticalGraph::Data(data) => {
                // Telegram for macOS leaves out graphs without values as well.
                let Some(graph) = Graph::parse(&data.json_data, self.kind) else {
                    self.group.set_visible(false);
                    return;
                };
                let window = graph.first_window();
                self.chart.show(&self.title, Rc::new(graph), window);
                self.stack.set_visible_child_name("chart");
                if self.kind == Kind::Pair && !data.zoom_token.is_empty() {
                    self.offer_hours(data.zoom_token.clone());
                }
            }
            StatisticalGraph::Async(_) => {}
            StatisticalGraph::Error(error) if error.error_message.is_empty() => {
                self.group.set_visible(false);
            }
            StatisticalGraph::Error(error) => self.fail(&error.error_message),
        }
    }

    fn fail(&self, error: &str) {
        self.error.set_label(error);
        self.stack.set_visible_child_name("error");
    }

    fn offer_hours(self: &Rc<Self>, token: String) {
        let weak = Rc::downgrade(self);
        self.chart.connect_detail(move |moment| {
            let Some(shown) = weak.upgrade() else {
                return;
            };
            if shown.days.borrow().is_some() {
                return;
            }
            let request =
                functions::get_statistical_graph(shown.chat_id, token.clone(), moment, client_id());
            relm4::spawn_local(async move {
                if let Ok(StatisticalGraph::Data(data)) = call(request).await {
                    shown.zoom_in(&data.json_data);
                }
            });
        });
    }

    fn zoom_in(self: &Rc<Self>, json: &str) {
        let hours = Graph::parse(json, self.kind);
        let (Some(hours), Some(days)) = (hours, self.chart.graph()) else {
            return;
        };
        if self.days.borrow().is_some() {
            return;
        }
        self.days.replace(Some((days, self.chart.window())));
        self.chart.show(&self.title, Rc::new(hours), Window::WHOLE);
        self.zoom_out.set_visible(true);
    }

    fn zoom_out(self: &Rc<Self>) {
        if let Some((days, window)) = self.days.take() {
            self.chart.show(&self.title, days, window);
            self.zoom_out.set_visible(false);
        }
    }
}
