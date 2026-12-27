//! Which media are downloaded without being asked for: by the kind of chat, the kind of file and
//! its size.

const MEGABYTE: i64 = 1024 * 1024;
/// The steps of Telegram for macOS; the last one is any size.
pub const LIMITS: [Option<i64>; 9] = [
    Some(MEGABYTE),
    Some(5 * MEGABYTE),
    Some(10 * MEGABYTE),
    Some(50 * MEGABYTE),
    Some(100 * MEGABYTE),
    Some(300 * MEGABYTE),
    Some(500 * MEGABYTE),
    Some(2000 * MEGABYTE),
    None,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    PrivateChats,
    Groups,
    Channels,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::PrivateChats, Place::Groups, Place::Channels];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photos,
    /// GIFs and video messages too.
    Videos,
    /// Also music.
    Files,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Photos, Kind::Videos, Kind::Files];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub is_on: bool,
    /// In bytes.
    pub limit: Option<i64>,
}

/// For each kind of file.
pub type Rules = [Rule; Kind::ALL.len()];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoDownload {
    pub is_on: bool,
    pub rules: [Rules; Place::ALL.len()],
}

impl Default for AutoDownload {
    /// As in Telegram for macOS.
    fn default() -> Self {
        let rule = |is_on, limit| Rule { is_on, limit };
        let rules = [
            rule(true, None),
            rule(true, Some(10 * MEGABYTE)),
            rule(false, Some(10 * MEGABYTE)),
        ];
        Self {
            is_on: true,
            rules: [rules; Place::ALL.len()],
        }
    }
}

impl AutoDownload {
    pub fn rule(&self, place: Place, kind: Kind) -> Rule {
        self.rules[place as usize][kind as usize]
    }

    pub fn rule_mut(&mut self, place: Place, kind: Kind) -> &mut Rule {
        &mut self.rules[place as usize][kind as usize]
    }

    pub fn allows(&self, place: Place, kind: Kind, size: i64) -> bool {
        let rule = self.rule(place, kind);
        self.is_on && rule.is_on && rule.limit.is_none_or(|limit| size <= limit)
    }
}

/// Such as "on 0,on 10485760,off 10485760", where 0 is any size.
pub fn to_text(rules: &Rules) -> String {
    let parts = rules.map(|rule| {
        let word = if rule.is_on { "on" } else { "off" };
        format!("{word} {}", rule.limit.unwrap_or(0))
    });
    parts.join(",")
}

pub fn from_text(text: &str) -> Option<Rules> {
    let rules = text.split(',').map(|part| {
        let (word, limit) = part.split_once(' ')?;
        let limit = limit.parse().ok()?;
        Some(Rule {
            is_on: word == "on",
            limit: Some(limit).filter(|limit| *limit > 0),
        })
    });
    rules.collect::<Option<Vec<_>>>()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_survive_being_saved() {
        let mut settings = AutoDownload::default();
        settings.rule_mut(Place::Groups, Kind::Files).is_on = true;
        for rules in settings.rules {
            assert_eq!(from_text(&to_text(&rules)), Some(rules));
        }
        assert_eq!(from_text("on 5"), None);
        assert_eq!(from_text("nonsense"), None);
    }

    #[test]
    fn a_limit_counts_for_its_chats_and_files_only() {
        let mut settings = AutoDownload::default();
        settings.rule_mut(Place::Channels, Kind::Photos).limit = Some(MEGABYTE);
        let big = 2 * MEGABYTE;
        assert!(!settings.allows(Place::Channels, Kind::Photos, big));
        assert!(settings.allows(Place::Groups, Kind::Photos, big));
        assert!(settings.allows(Place::Channels, Kind::Videos, big));
        assert!(!settings.allows(Place::Channels, Kind::Files, 1));
        settings.is_on = false;
        assert!(!settings.allows(Place::Groups, Kind::Photos, 1));
    }
}
