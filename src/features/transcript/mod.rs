//! Voice and video messages as text, recognized by Telegram's servers: without a limit with
//! Telegram Premium, else a few short ones a week.

use std::cell::{Cell, RefCell};

use gettextrs::{gettext, ngettext};
use tdlib_rs::enums::{MessageContent, OptionValue, SpeechRecognitionResult, Update};
use tdlib_rs::types::UpdateSpeechRecognitionTrial;

use crate::components::message_bubble::MessageRow;
use crate::components::widgets::MenuEntry;
use crate::features::media::MediaKind;
use crate::libs::format::{format_day, format_time};

const TOO_LONG: &str = "MSG_VOICE_TOO_LONG";

thread_local! {
    static IS_PREMIUM: Cell<bool> = const { Cell::new(false) };
    static TRIAL: RefCell<UpdateSpeechRecognitionTrial> = RefCell::default();
}

#[derive(Clone, Debug, PartialEq)]
pub enum Transcript {
    /// What is recognized so far.
    Pending(String),
    Text(String),
    Failed {
        is_too_long: bool,
    },
}

impl Transcript {
    pub fn of(content: &MessageContent) -> Option<Self> {
        let result = match content {
            MessageContent::MessageVoiceNote(m) => &m.voice_note.speech_recognition_result,
            MessageContent::MessageVideoNote(m) => &m.video_note.speech_recognition_result,
            _ => return None,
        };
        Some(match result.as_ref()? {
            SpeechRecognitionResult::Pending(result) => {
                Transcript::Pending(result.partial_text.clone())
            }
            SpeechRecognitionResult::Text(result) => Transcript::Text(result.text.clone()),
            SpeechRecognitionResult::Error(result) => Transcript::Failed {
                is_too_long: result.error.message == TOO_LONG,
            },
        })
    }
}

/// Learns from TDLib's updates what the account may do.
pub fn follow(update: &Update) {
    match update {
        Update::Option(option) if option.name == "is_premium" => {
            let is_premium = matches!(&option.value, OptionValue::Boolean(value) if value.value);
            IS_PREMIUM.set(is_premium);
        }
        Update::SpeechRecognitionTrial(trial) => {
            TRIAL.replace(trial.clone());
        }
        _ => {}
    }
}

/// Another account.
pub fn reset() {
    IS_PREMIUM.set(false);
    TRIAL.take();
}

/// Whether to offer it at all, as on macOS: a trial that is used up still counts.
pub fn is_offered(row: &MessageRow) -> bool {
    let Some(media) = &row.media else {
        return false;
    };
    let has_speech = matches!(media.kind, MediaKind::VoiceNote | MediaKind::VideoNote);
    let is_allowed = IS_PREMIUM.get()
        || TRIAL.with_borrow(|trial| {
            trial.weekly_count > 0 && media.duration <= trial.max_media_duration
        });
    let is_sent = row.scheduled.is_none() && !row.is_unsent();
    has_speech && is_sent && (row.transcript.is_some() || is_allowed)
}

/// Why there can't be another one now.
pub fn refusal() -> Option<String> {
    let trial = TRIAL.with_borrow(Clone::clone);
    if IS_PREMIUM.get() || trial.left_count > 0 {
        return None;
    }
    let used = ngettext(
        "You have used your {count} free transcription this week.",
        "You have used all your {count} free transcriptions this week.",
        trial.weekly_count as u32,
    )
    .replace("{count}", &trial.weekly_count.to_string());
    if trial.next_reset_date == 0 {
        return Some(used);
    }
    let date = trial.next_reset_date;
    let date = format!("{}, {}", format_day(date), format_time(date));
    let wait = gettext("Wait until {date} or subscribe to Telegram Premium.");
    Some(format!("{used} {}", wait.replace("{date}", &date)))
}

/// How many are left, for those who have to count.
pub fn remaining() -> Option<String> {
    let left = TRIAL.with_borrow(|trial| trial.left_count);
    (!IS_PREMIUM.get()).then(|| {
        ngettext(
            "You have {count} free transcription left this week.",
            "You have {count} free transcriptions left this week.",
            left as u32,
        )
        .replace("{count}", &left.to_string())
    })
}

/// What stands under the message while its transcript is open.
pub fn shown_text(row: &MessageRow) -> Option<String> {
    if !row.is_transcript_open {
        return None;
    }
    Some(match &row.transcript {
        None => "…".to_owned(),
        Some(Transcript::Pending(text)) => format!("{text}…"),
        Some(Transcript::Text(text)) if text.is_empty() => gettext("No words were recognized"),
        Some(Transcript::Text(text)) => text.clone(),
        Some(Transcript::Failed { is_too_long: true }) => {
            gettext("The message is too long to transcribe")
        }
        Some(Transcript::Failed { is_too_long: false }) => {
            gettext("Telegram couldn't transcribe it")
        }
    })
}

pub fn label(row: &MessageRow) -> String {
    if row.is_transcript_open {
        gettext("Hide Transcription")
    } else {
        gettext("Transcribe")
    }
}

pub fn menu_entry(row: &MessageRow) -> Option<MenuEntry> {
    is_offered(row).then(|| MenuEntry {
        label: label(row),
        action: "msg.transcribe",
        target: Some(row.id.into()),
    })
}

pub fn copy_entry(row: &MessageRow) -> Option<MenuEntry> {
    text_to_copy(row).map(|_| MenuEntry {
        label: gettext("Copy Transcription"),
        action: "msg.copy-transcript",
        target: Some(row.id.into()),
    })
}

pub fn text_to_copy(row: &MessageRow) -> Option<&str> {
    match &row.transcript {
        Some(Transcript::Text(text)) if row.is_transcript_open && !text.is_empty() => Some(text),
        _ => None,
    }
}
