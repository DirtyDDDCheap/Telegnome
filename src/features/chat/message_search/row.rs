use relm4::adw::prelude::*;
use relm4::typed_view::list::RelmListItem;
use relm4::{RelmWidgetExt, gtk};
use tdlib_rs::types::FormattedText;

use crate::components::custom_emoji::{EmojiLabel, PREVIEW_SIDE, places_in};

pub struct SearchResultRow {
    pub message_id: i64,
    pub author: String,
    pub date: String,
    pub text: FormattedText,
}

pub struct SearchResultWidgets {
    author: gtk::Label,
    date: gtk::Label,
    text: gtk::Label,
    places: EmojiLabel,
}

impl RelmListItem for SearchResultRow {
    type Root = gtk::Box;
    type Widgets = SearchResultWidgets;

    fn setup(_item: &gtk::ListItem) -> (gtk::Box, SearchResultWidgets) {
        let text = gtk::Label::builder()
            .css_classes(["dim-label"])
            .xalign(0.0)
            .wrap(true)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let places = EmojiLabel::new(&text, PREVIEW_SIDE);
        let text_root = &places.root;
        relm4::view! {
            root = gtk::Box {
                set_orientation: gtk::Orientation::Vertical,
                set_spacing: 4,
                set_margin_all: 8,

                gtk::Box {
                    set_spacing: 8,

                    #[name = "author"]
                    gtk::Label {
                        add_css_class: "heading",
                        set_xalign: 0.0,
                        set_hexpand: true,
                        set_ellipsize: gtk::pango::EllipsizeMode::End,
                    },

                    #[name = "date"]
                    gtk::Label {
                        add_css_class: "caption",
                        add_css_class: "dim-label",
                        add_css_class: "numeric",
                    },
                },

                #[local_ref]
                text_root -> gtk::Overlay {},
            }
        }

        let widgets = SearchResultWidgets {
            author,
            date,
            text,
            places,
        };
        (root, widgets)
    }

    fn bind(&mut self, widgets: &mut SearchResultWidgets, _root: &mut gtk::Box) {
        widgets.author.set_label(&self.author);
        widgets.date.set_label(&self.date);
        widgets.text.set_label(&self.text.text);
        widgets.places.bind(places_in(&self.text));
    }
}
