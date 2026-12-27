//! What the button of the empty message box records: a voice message or a round video message.

use std::path::PathBuf;
use std::time::Duration;

use gettextrs::gettext;
use relm4::gtk::glib;
use tdlib_rs::enums::{InputFile, InputMessageContent};
use tdlib_rs::types::{
    InputFileLocal, InputMessageVideoNote, InputMessageVoiceNote, InputThumbnail, InputVideoNote,
    InputVoiceNote,
};

use super::video_circle::{VideoCircle, VideoSession};
use crate::features::media::encode_waveform;
use crate::libs::format::format_duration;
use crate::libs::recorder::{self, Clip, Recorder, WAVEFORM_SAMPLES, resample};
use crate::libs::video_note;

/// Letting go earlier than this was no message.
pub const SHORTEST: Duration = Duration::from_millis(700);

/// A finished recording.
#[derive(Debug)]
pub enum Take {
    Voice(Clip),
    Video {
        clip: Clip,
        thumbnail: Option<PathBuf>,
    },
}

#[derive(Debug)]
pub enum Event {
    Level { level: u8, elapsed: Duration },
    Done(Take),
    Failed(String),
}

pub enum Recording {
    Voice(Recorder),
    Video(VideoSession),
}

impl Recording {
    pub fn start(
        is_video: bool,
        circle: &VideoCircle,
        so_far: Duration,
        on_event: impl Fn(Event) + 'static,
    ) -> Result<Self, String> {
        if is_video {
            return Ok(Self::Video(circle.record(so_far, on_event)));
        }
        Recorder::start(move |event| {
            on_event(match event {
                recorder::Event::Level { level, elapsed } => Event::Level { level, elapsed },
                recorder::Event::Done(clip) => Event::Done(Take::Voice(clip)),
                recorder::Event::Failed(error) => Event::Failed(error),
            });
        })
        .map(Self::Voice)
    }

    /// `Event::Done` follows; false when there is nothing to finish.
    pub fn stop(&self) -> bool {
        match self {
            Self::Voice(recorder) => recorder.stop(),
            Self::Video(session) => session.stop(),
        }
    }

    pub fn cancel(self) {
        match self {
            Self::Voice(recorder) => recorder.cancel(),
            Self::Video(session) => session.cancel(),
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self, Self::Video(_))
    }
}

impl Take {
    pub fn discard(&self) {
        let (path, thumbnail) = match self {
            Self::Voice(clip) => (&clip.path, None),
            Self::Video { clip, thumbnail } => (&clip.path, thumbnail.as_ref()),
        };
        for path in std::iter::once(path).chain(thumbnail) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn content(&self) -> InputMessageContent {
        match self {
            Self::Voice(clip) => voice_content(clip),
            Self::Video { clip, thumbnail } => {
                InputMessageContent::InputMessageVideoNote(InputMessageVideoNote {
                    video_note: InputVideoNote {
                        video_note: local_file(&clip.path),
                        thumbnail: thumbnail.as_ref().map(|path| InputThumbnail {
                            thumbnail: local_file(path),
                            width: video_note::SIDE,
                            height: video_note::SIDE,
                        }),
                        duration: (clip.length.as_secs_f64().round() as i32).max(1),
                        length: video_note::SIDE,
                    },
                    self_destruct_type: None,
                })
            }
        }
    }
}

fn voice_content(clip: &Clip) -> InputMessageContent {
    InputMessageContent::InputMessageVoiceNote(InputMessageVoiceNote {
        voice_note: InputVoiceNote {
            voice_note: local_file(&clip.path),
            duration: i32::try_from(clip.length.as_secs()).unwrap_or(i32::MAX),
            // TDLib's bytes travel as base64 text.
            waveform: glib::base64_encode(&encode_waveform(&resample(
                &clip.levels,
                WAVEFORM_SAMPLES,
            )))
            .into(),
        },
        self_destruct_type: None,
        caption: None,
    })
}

fn local_file(path: &std::path::Path) -> InputFile {
    InputFile::Local(InputFileLocal {
        path: path.to_string_lossy().into_owned(),
    })
}

/// What the send button does now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ButtonMode {
    Send,
    Voice,
    Video,
}

impl ButtonMode {
    pub fn icon(self) -> &'static str {
        match self {
            Self::Send => "ggram-send-symbolic",
            Self::Voice => "ggram-mic-symbolic",
            Self::Video => "ggram-video-symbolic",
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Send => gettext("Send Message"),
            Self::Voice => gettext("Voice message"),
            Self::Video => gettext("Video message"),
        }
    }

    pub fn tooltip(self) -> String {
        match self {
            Self::Send => self.label(),
            Self::Voice => gettext("Hold to record voice. Click to switch to video."),
            Self::Video => gettext("Hold to record video. Click to switch to voice."),
        }
    }
}

/// "0:07" while recording.
pub fn elapsed_label(elapsed: Duration) -> String {
    format_duration(i32::try_from(elapsed.as_secs()).unwrap_or(i32::MAX))
}
