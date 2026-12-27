//! When a message goes out, and whether it makes a sound.

use tdlib_rs::enums::MessageSchedulingState;
use tdlib_rs::types::MessageSendOptions;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Delivery {
    #[default]
    Now,
    Silent,
    Later(MessageSchedulingState),
}

impl Delivery {
    pub fn options(self) -> Option<MessageSendOptions> {
        let (disable_notification, scheduling_state) = match self {
            Delivery::Now => return None,
            Delivery::Silent => (true, None),
            Delivery::Later(state) => (false, Some(state)),
        };
        Some(MessageSendOptions {
            disable_notification,
            scheduling_state,
            ..Default::default()
        })
    }
}
