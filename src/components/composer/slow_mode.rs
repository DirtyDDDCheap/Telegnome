//! Slow mode: members of a group wait between two messages, and the send button counts down.

use std::time::{Duration, Instant};

use gettextrs::gettext;
use relm4::ComponentSender;
use relm4::gtk::glib;
use tdlib_rs::enums::{ChatMemberStatus, SupergroupFullInfo};
use tdlib_rs::functions;
use tdlib_rs::types::SupergroupFullInfo as FullInfo;

use super::{Composer, ComposerCmd, ComposerMsg, ComposerOutput};
use crate::features::picker::Pick;
use crate::libs::format::format_duration;
use crate::libs::tdlib::{self, call};

#[derive(Debug, Default)]
pub struct SlowMode {
    /// Between two messages.
    delay: Duration,
    until: Option<Instant>,
    is_counting: bool,
}

impl SlowMode {
    fn new(info: &FullInfo) -> Self {
        let seconds = |seconds: f64| Duration::try_from_secs_f64(seconds).unwrap_or_default();
        let left = seconds(info.slow_mode_delay_expires_in);
        Self {
            delay: seconds(info.slow_mode_delay.into()),
            until: (!left.is_zero()).then(|| Instant::now() + left),
            is_counting: false,
        }
    }

    /// In whole seconds, the one that has begun included.
    fn left(&self, now: Instant) -> Option<i32> {
        let left = self.until?.checked_duration_since(now)?;
        let seconds = left.as_millis().div_ceil(1000);
        i32::try_from(seconds).ok().filter(|seconds| *seconds > 0)
    }
}

impl Composer {
    pub(super) fn load_slow_mode(&mut self, sender: &ComponentSender<Self>) {
        self.slow_mode = SlowMode::default();
        let Some((chat_id, supergroup_id)) = self.slow_group() else {
            return;
        };
        sender.oneshot_command(async move {
            let request = functions::get_supergroup_full_info(supergroup_id, tdlib::client_id());
            match call(request).await {
                Ok(SupergroupFullInfo::SupergroupFullInfo(info)) => ComposerCmd::SlowMode {
                    chat_id,
                    info: Box::new(info),
                },
                // Telegram refuses the message itself then.
                Err(_) => ComposerCmd::Done,
            }
        });
    }

    /// The open chat, if the user has to wait there; its admins don't.
    fn slow_group(&self) -> Option<(i64, i64)> {
        let store = self.store.borrow();
        let chat = store.chats.get(&self.chat_id?)?;
        let group = store.supergroup(chat)?;
        let is_admin = matches!(
            group.status,
            ChatMemberStatus::Creator(_) | ChatMemberStatus::Administrator(_)
        );
        (group.is_slow_mode_enabled && !is_admin).then_some((chat.id, group.id))
    }

    pub(super) fn slow_mode_changed(
        &mut self,
        chat_id: i64,
        info: &FullInfo,
        sender: &ComponentSender<Self>,
    ) {
        if self.slow_group().is_some_and(|(id, _)| id == chat_id) {
            let is_counting = self.slow_mode.is_counting;
            self.slow_mode = SlowMode {
                is_counting,
                ..SlowMode::new(info)
            };
            self.count_down(sender);
        }
    }

    pub(super) fn message_sent(&mut self, sender: &ComponentSender<Self>) {
        if !self.slow_mode.delay.is_zero() && self.slow_group().is_some() {
            self.slow_mode.until = Some(Instant::now() + self.slow_mode.delay);
            self.count_down(sender);
        }
    }

    /// Each second draws the button again, as long as there is something to count.
    fn count_down(&mut self, sender: &ComponentSender<Self>) {
        if self.slow_mode.is_counting || self.seconds_to_wait().is_none() {
            return;
        }
        self.slow_mode.is_counting = true;
        let input = sender.input_sender().clone();
        glib::timeout_add_local_once(Duration::from_secs(1), move || {
            let _ = input.send(ComposerMsg::CountDown);
        });
    }

    pub(super) fn count_on(&mut self, sender: &ComponentSender<Self>) {
        self.slow_mode.is_counting = false;
        self.count_down(sender);
    }

    fn seconds_to_wait(&self) -> Option<i32> {
        self.slow_mode.left(Instant::now())
    }

    /// What the send button shows in place of its icon. A scheduled message and an edit don't
    /// wait, and a recording that goes on ends as usual.
    pub(super) fn countdown(&self) -> Option<String> {
        let is_free = self.is_schedule || self.state.is_editing() || self.recorder.is_some();
        self.seconds_to_wait()
            .filter(|_| !is_free)
            .map(format_duration)
    }

    /// Says so when `msg` has to wait.
    pub(super) fn is_too_early(&self, msg: &ComposerMsg, sender: &ComponentSender<Self>) -> bool {
        let sends = matches!(
            msg,
            ComposerMsg::Send
                | ComposerMsg::SendButton
                | ComposerMsg::Hold(super::Hold::Start)
                | ComposerMsg::Record
                | ComposerMsg::AttachMenu
                | ComposerMsg::PickFiles
                | ComposerMsg::Preview(_)
                | ComposerMsg::SendContent(_)
                | ComposerMsg::Inline(super::inline_results::Event::Pick(_))
                | ComposerMsg::Pick(Pick::Message(_))
        );
        let Some(left) = self.countdown().filter(|_| sends) else {
            return false;
        };
        let notice = gettext("Slow Mode is active. You can send your next message in {time}.")
            .replace("{time}", &left);
        let _ = sender.output(ComposerOutput::Toast(notice));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_begun_second() {
        let now = Instant::now();
        let slow_mode = |millis| SlowMode {
            until: Some(now + Duration::from_millis(millis)),
            ..Default::default()
        };
        assert_eq!(slow_mode(30_000).left(now), Some(30));
        assert_eq!(slow_mode(29_100).left(now), Some(30));
        assert_eq!(slow_mode(0).left(now), None);
        let later = now + Duration::from_secs(31);
        assert_eq!(slow_mode(30_000).left(later), None);
        assert_eq!(SlowMode::default().left(now), None);
    }
}
