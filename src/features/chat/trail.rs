//! What was open before, for the back button: chats, comments, topics and profiles, one step each, like
//! the pages of a browser. Opening a chat from the chat list starts over.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Chat(i64),
    /// The comments of a post, by its channel.
    Comments {
        chat_id: i64,
        message_id: i64,
    },
    Topic {
        chat_id: i64,
        topic_id: i32,
    },
    /// The messages saved from one chat.
    Saved(i64),
    /// The messages of a chat that wait for their time.
    Schedule(i64),
    Profile(i64),
}

/// A place on its way to be shown, which may have to load first.
#[derive(Clone, Debug)]
pub struct Visit {
    pub place: Place,
    /// Where Back leads from there.
    pub trail: Vec<Place>,
    pub is_back: bool,
}

impl Visit {
    /// Goes on from `current`; `None` when it is there already.
    pub fn onward(trail: &[Place], current: Option<Place>, place: Place) -> Option<Self> {
        if current == Some(place) {
            return None;
        }
        let mut trail = trail.to_vec();
        trail.extend(current);
        Some(Self {
            place,
            trail,
            is_back: false,
        })
    }

    pub fn back(trail: &[Place]) -> Option<Self> {
        let (&place, rest) = trail.split_last()?;
        Some(Self {
            place,
            trail: rest.to_vec(),
            is_back: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_undoes_one_step_at_a_time() {
        let steps = [Place::Chat(1), Place::Profile(2), Place::Chat(2)];
        let (mut trail, mut current) = (Vec::new(), None);
        for place in steps {
            let visit = Visit::onward(&trail, current, place).unwrap();
            (trail, current) = (visit.trail, Some(visit.place));
        }
        assert!(Visit::onward(&trail, current, Place::Chat(2)).is_none());

        for place in [Place::Profile(2), Place::Chat(1)] {
            let visit = Visit::back(&trail).unwrap();
            assert_eq!(visit.place, place);
            trail = visit.trail;
        }
        assert!(Visit::back(&trail).is_none());
    }
}
