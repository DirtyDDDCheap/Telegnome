//! What happens after a press on a button under a message.

use gettextrs::gettext;
use relm4::adw::{self, prelude::*};
use relm4::gtk;
use tdlib_rs::enums::{
    CallbackQueryAnswer, CallbackQueryPayload, HttpUrl, InlineKeyboardButtonType as Kind,
    LoginUrlInfo, TargetChat,
};
use tdlib_rs::functions;
use tdlib_rs::types::{
    CallbackQueryPayloadData, CallbackQueryPayloadDataWithPassword, CallbackQueryPayloadGame,
    LoginUrlInfoRequestConfirmation, TargetChatTypes,
};

use crate::components::links;
use crate::features::media::paid;
use crate::libs::tdlib::{self, TdError, call};

/// Telegram's error for a bot that is down or slow.
const NO_ANSWER: i32 = 502;

pub struct Pressed {
    pub chat_id: i64,
    pub message_id: i64,
    pub kind: Kind,
    pub bot_name: String,
    pub own_name: String,
    /// What the bot calls the game of the message.
    pub game: Option<String>,
}

#[derive(Debug)]
pub enum Outcome {
    Toast(String),
    /// To open like a link in the message's text.
    Link(String),
    /// A question to this bot, for the message box.
    Ask {
        query: String,
        /// `None` asks in the open chat.
        elsewhere: Option<TargetChatTypes>,
    },
}

pub fn unsupported() -> String {
    gettext("This button isn't supported yet")
}

pub fn press(parent: &gtk::Widget, pressed: Pressed, emit: impl Fn(Outcome) + Clone + 'static) {
    match &pressed.kind {
        Kind::Url(link) => emit(Outcome::Link(link.url.clone())),
        Kind::User(user) => emit(Outcome::Link(links::user_link(user.user_id))),
        Kind::CopyText(copied) => emit(Outcome::Link(links::copy_link(&copied.text))),
        Kind::Callback(callback) => {
            let data = callback.data.clone();
            let payload = CallbackQueryPayload::Data(CallbackQueryPayloadData { data });
            ask_bot(parent, &pressed, payload, emit);
        }
        Kind::CallbackWithPassword(callback) => {
            let (data, owner) = (callback.data.clone(), parent.clone());
            ask_password(parent, move |password| {
                let payload =
                    CallbackQueryPayload::DataWithPassword(CallbackQueryPayloadDataWithPassword {
                        password,
                        data: data.clone(),
                    });
                ask_bot(&owner, &pressed, payload, emit.clone());
            });
        }
        Kind::LoginUrl(login) => {
            let (id, url) = (login.id, login.url.clone());
            log_in(parent, pressed, id, url, emit);
        }
        Kind::Disabled => {}
        Kind::SwitchInline(switch) => {
            let query = switch.query.clone();
            emit(match &switch.target_chat {
                TargetChat::Current => Outcome::Ask {
                    query,
                    elsewhere: None,
                },
                TargetChat::Chosen(chosen) => Outcome::Ask {
                    query,
                    elsewhere: Some(chosen.types.clone()),
                },
                TargetChat::InternalLink(_) => Outcome::Toast(unsupported()),
            });
        }
        Kind::CallbackGame => {
            let Some(game_short_name) = pressed.game.clone() else {
                return emit(Outcome::Toast(unsupported()));
            };
            let payload = CallbackQueryPayload::Game(CallbackQueryPayloadGame { game_short_name });
            ask_bot(parent, &pressed, payload, emit);
        }
        Kind::Buy => emit(Outcome::Toast(paid::unavailable())),
        Kind::WebApp(_) => emit(Outcome::Toast(unsupported())),
    }
}

fn ask_bot(
    parent: &gtk::Widget,
    pressed: &Pressed,
    payload: CallbackQueryPayload,
    emit: impl Fn(Outcome) + 'static,
) {
    let parent = parent.clone();
    let (chat_id, message_id) = (pressed.chat_id, pressed.message_id);
    let name = pressed.bot_name.clone();
    relm4::spawn_local(async move {
        let answer =
            functions::get_callback_query_answer(chat_id, message_id, payload, tdlib::client_id());
        let CallbackQueryAnswer::CallbackQueryAnswer(answer) = match answer.await {
            Ok(answer) => answer,
            Err(error) if error.code == NO_ANSWER => {
                emit(Outcome::Toast(gettext("The bot didn't answer in time")));
                return;
            }
            Err(error) => {
                emit(Outcome::Toast(error.message));
                return;
            }
        };
        if !answer.url.is_empty() {
            emit(Outcome::Link(answer.url));
        } else if answer.show_alert {
            let dialog = adw::AlertDialog::new(Some(&name), Some(&answer.text));
            dialog.add_response("ok", &gettext("_OK"));
            dialog.present(Some(&parent));
        } else if !answer.text.is_empty() {
            emit(Outcome::Toast(answer.text));
        }
    });
}

fn ask_password(parent: &gtk::Widget, on_password: impl Fn(String) + 'static) {
    let entry = gtk::PasswordEntry::builder()
        .show_peek_icon(true)
        .activates_default(true)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Two-Step Verification"))
        .body(gettext(
            "Please enter your 2-Step verification password to complete this action.",
        ))
        .extra_child(&entry)
        .default_response("accept")
        .close_response("cancel")
        .build();
    let (cancel, accept) = (gettext("_Cancel"), gettext("_Continue"));
    dialog.add_responses(&[("cancel", &cancel), ("accept", &accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    let password = entry.clone();
    dialog.connect_response(Some("accept"), move |_, _| {
        on_password(password.text().into());
    });
    dialog.present(Some(parent));
    entry.grab_focus();
}

/// Opens a website that may know the user by their account. Without an answer about that from
/// Telegram the button is an ordinary link.
fn log_in(
    parent: &gtk::Widget,
    pressed: Pressed,
    button_id: i64,
    url: String,
    emit: impl Fn(Outcome) + Clone + 'static,
) {
    let parent = parent.clone();
    relm4::spawn_local(async move {
        let info = call(functions::get_login_url_info(
            pressed.chat_id,
            pressed.message_id,
            button_id,
            tdlib::client_id(),
        ));
        match info.await {
            Ok(LoginUrlInfo::Open(open)) if open.skip_confirmation => {
                links::launch(&parent, &open.url);
            }
            Ok(LoginUrlInfo::Open(open)) => emit(Outcome::Link(open.url)),
            Ok(LoginUrlInfo::RequestConfirmation(request)) => {
                ask_to_log_in(&parent, pressed, button_id, request, emit);
            }
            Err(_) => emit(Outcome::Link(url)),
        }
    });
}

fn ask_to_log_in(
    parent: &gtk::Widget,
    pressed: Pressed,
    button_id: i64,
    request: LoginUrlInfoRequestConfirmation,
    emit: impl Fn(Outcome) + Clone + 'static,
) {
    let check = |label: String| {
        let label = gtk::Label::builder()
            .label(label)
            .wrap(true)
            .xalign(0.0)
            .build();
        gtk::CheckButton::builder()
            .child(&label)
            .active(true)
            .build()
    };
    let log_in = check(
        gettext("Log in to {site} as {name}")
            .replace("{site}", &request.domain)
            .replace("{name}", &pressed.own_name),
    );
    let may_write =
        check(gettext("Allow {name} to send me messages").replace("{name}", &pressed.bot_name));
    may_write.set_visible(request.request_write_access);
    log_in
        .bind_property("active", &may_write, "sensitive")
        .sync_create()
        .build();
    let checks = gtk::Box::new(gtk::Orientation::Vertical, 6);
    checks.append(&log_in);
    checks.append(&may_write);

    let dialog = adw::AlertDialog::builder()
        .heading(gettext("Open This Link?"))
        .body(&request.url)
        .extra_child(&checks)
        .default_response("accept")
        .close_response("cancel")
        .build();
    let (cancel, accept) = (gettext("_Cancel"), gettext("_Open"));
    dialog.add_responses(&[("cancel", &cancel), ("accept", &accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    let owner = parent.clone();
    dialog.connect_response(Some("accept"), move |_, _| {
        if !log_in.is_active() {
            links::launch(&owner, &request.url);
            return;
        }
        let allows_write = request.request_write_access && may_write.is_active();
        let place = (pressed.chat_id, pressed.message_id, button_id);
        let (owner, emit) = (owner.clone(), emit.clone());
        relm4::spawn_local(async move {
            match login_url(place, allows_write).await {
                Ok(url) => links::launch(&owner, &url),
                Err(error) => emit(Outcome::Toast(error.to_string())),
            }
        });
    });
    dialog.present(Some(parent));
}

async fn login_url(
    (chat_id, message_id, button_id): (i64, i64, i64),
    allows_write: bool,
) -> Result<String, TdError> {
    let url = functions::get_login_url(
        chat_id,
        message_id,
        button_id,
        allows_write,
        tdlib::client_id(),
    );
    call(url).await.map(|HttpUrl::HttpUrl(url)| url.url)
}
