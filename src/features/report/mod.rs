//! Reports messages or a whole chat to Telegram's moderators. Telegram asks what is wrong, one
//! question after the other, until it has enough.

use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{adw, gtk};
use tdlib_rs::enums::ReportChatResult;
use tdlib_rs::functions;
use tdlib_rs::types::ReportOption;

use crate::components::text_area_row::TextAreaRow;
use crate::libs::tdlib::{self, call};

const DIALOG_WIDTH: i32 = 380;
const TEXT_LIMIT: i32 = 1024;

struct Report {
    chat_id: i64,
    message_ids: Vec<i64>,
    dialog: adw::Dialog,
    pages: adw::NavigationView,
    parent: glib::WeakRef<gtk::Widget>,
    on_notice: Box<dyn Fn(bool, String)>,
}

/// Without messages it is about the whole chat. `on_notice` gets whether Telegram took the report,
/// and the thanks or what went wrong.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    chat_id: i64,
    message_ids: Vec<i64>,
    on_notice: impl Fn(bool, String) + 'static,
) {
    let pages = adw::NavigationView::new();
    let dialog = adw::Dialog::builder()
        .title(gettext("Report"))
        .content_width(DIALOG_WIDTH)
        .child(&pages)
        .build();
    // The rows hold the report, and it holds the dialog they are in.
    dialog.connect_closed(|dialog| dialog.set_child(None::<&gtk::Widget>));
    let report = Rc::new(Report {
        chat_id,
        message_ids,
        dialog,
        pages,
        parent: parent.upcast_ref::<gtk::Widget>().downgrade(),
        on_notice: Box::new(on_notice),
    });
    report.send(String::new(), String::new());
}

impl Report {
    /// Nothing is chosen in the first request, which only asks for the questions.
    fn send(self: &Rc<Self>, option_id: String, text: String) {
        let report = self.clone();
        glib::spawn_future_local(async move {
            let request = functions::report_chat(
                report.chat_id,
                option_id,
                report.message_ids.clone(),
                text,
                tdlib::client_id(),
            );
            match call(request).await {
                Ok(ReportChatResult::OptionRequired(question)) => {
                    report.show(&report.question(&question.title, question.options));
                }
                Ok(ReportChatResult::TextRequired(text)) => {
                    report.show(&report.details(text.option_id, text.is_optional));
                }
                Ok(ReportChatResult::Ok) => report.end(
                    true,
                    gettext("Thank you! Your report will be reviewed by our team."),
                ),
                Ok(ReportChatResult::MessagesRequired) => report.end(
                    false,
                    gettext("Telegram needs to know the messages. Report them from their menu."),
                ),
                Err(error) => report.end(false, error.to_string()),
            }
        });
    }

    fn end(&self, is_sent: bool, notice: String) {
        self.dialog.force_close();
        (self.on_notice)(is_sent, notice);
    }

    fn show(&self, page: &adw::NavigationPage) {
        let is_first = self.pages.visible_page().is_none();
        self.pages.push(page);
        if is_first && let Some(parent) = self.parent.upgrade() {
            self.dialog.present(Some(&parent));
        }
    }

    fn question(self: &Rc<Self>, title: &str, options: Vec<ReportOption>) -> adw::NavigationPage {
        let group = adw::PreferencesGroup::new();
        for option in options {
            let row = adw::ActionRow::builder()
                .title(&option.text)
                .use_markup(false)
                .activatable(true)
                .build();
            row.add_suffix(&gtk::Image::from_icon_name("ggram-forward-arrow-symbolic"));
            let report = self.clone();
            row.connect_activated(move |_| report.send(option.id.clone(), String::new()));
            group.add(&row);
        }
        page(title, &group)
    }

    fn details(self: &Rc<Self>, option_id: String, is_optional: bool) -> adw::NavigationPage {
        let text = TextAreaRow::new(&gettext("Additional details…"), TEXT_LIMIT);
        let group = adw::PreferencesGroup::builder()
            .description(gettext(
                "Please enter any additional details relevant for your report.",
            ))
            .build();
        group.add(&text.row);
        let send = gtk::Button::builder()
            .label(gettext("Report"))
            .css_classes(["pill", "destructive-action"])
            .halign(gtk::Align::Center)
            .sensitive(is_optional)
            .build();
        if !is_optional {
            let (button, typed) = (send.downgrade(), text.clone());
            text.connect_changed(move || {
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(!typed.text().is_empty());
                }
            });
        }
        let (report, field) = (self.clone(), text.clone());
        send.connect_clicked(move |button| {
            button.set_sensitive(false);
            report.send(option_id.clone(), text.text());
        });

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();
        content.append(&group);
        content.append(&send);
        let page = page(&gettext("Report"), &content);
        page.connect_shown(move |_| {
            field.grab_focus();
        });
        page
    }
}

fn page(title: &str, content: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let content = content.as_ref();
    content.set_margin_top(6);
    content.set_margin_bottom(24);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(content)
            .build(),
    ));
    adw::NavigationPage::new(&toolbar, title)
}
