//! The hub's own settings: its limits over all dictations, how long a dictation waits for a client,
//! the profiles a client may open, and the hints a client needs to cut its sound into parts.
//! Every limit has a default with its reason, and [`HubSettings::problems`] holds each to its
//! range.

use std::collections::BTreeMap;

use shruti_core::{SampleRate, Settings, SettingsDraft, SettingsProblem};

/// Checked settings for dictations a client may open by name, with the languages they hear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    settings: Settings,
    languages: Vec<String>,
}

impl Profile {
    /// Checks a draft into a profile.
    ///
    /// # Errors
    ///
    /// Every problem of the draft.
    pub fn from_draft(draft: &SettingsDraft) -> Result<Profile, Vec<SettingsProblem>> {
        let settings = Settings::check(draft)?;
        let languages = draft
            .languages
            .iter()
            .map(|language| language.code.clone())
            .collect();
        Ok(Profile {
            settings,
            languages,
        })
    }

    /// The checked settings.
    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The codes of its languages.
    #[must_use]
    pub fn languages(&self) -> &[String] {
        &self.languages
    }
}

/// Where a client should cut its sound into parts. The engine hears a part once it is cut, so
/// these decide how soon final words come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CuttingHints {
    /// Silence that ends a part.
    pub pause_ms: u64,
    /// Parts shorter than this are better joined to the next.
    pub part_ms_min: u64,
    /// Cut at the next short pause after this long.
    pub part_ms_soft_max: u64,
}

/// Who may take a dictation's speaker from a speaker who is there. A speaker resuming with the
/// lease its welcome gave it always may: that is the same speaker, back on a new connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Takeover {
    /// Nobody else: a second speaker is refused (`speakerPresent`).
    Never,
    /// Only a hello that asks to take over (`takeOver`), when the host's hook allows the role.
    Explicit,
    /// As in 1.0: also the same caller resuming (it has events) without a lease, and a hello that
    /// asks to take over.
    SameCaller,
}

impl Takeover {
    /// Its name in a config file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Takeover::Never => "never",
            Takeover::Explicit => "explicit",
            Takeover::SameCaller => "sameCaller",
        }
    }
}

/// The hub's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubSettings {
    /// Dictations at once.
    pub dictations_max: u64,
    /// Sound all dictations together may hold, in milliseconds: each dictation reserves its own
    /// `kept_sound_ms_max` when it opens, so one stalled dictation cannot use up the others' room.
    pub kept_sound_ms_total_max: u64,
    /// Sessions attached to one dictation at once.
    pub sessions_max: u64,
    /// Dictations one caller may have opened and still live at once: counted per person a
    /// service acts for (`onBehalfOf`), otherwise per principal; rebuilt dictations count for
    /// nobody.
    pub dictations_per_principal_max: u64,
    /// Sessions one caller may have attached at once, over every dictation: per person a service
    /// acts for (`onBehalfOf`), otherwise per principal.
    pub sessions_per_principal_max: u64,
    /// Messages waiting in one session's queue; past it the session is closed as too slow.
    pub queue_messages_max: u64,
    /// The most events sent one by one to a client that attaches; past it, a snapshot.
    pub resume_events_max: u64,
    /// How long a dictation with no client is kept, then ended and its journal deleted.
    pub resume_seconds: u64,
    /// A second speaker takes over and the first is closed as replaced; otherwise it is refused.
    /// Kept from 1.0: `true` lets any second speaker take over silently; prefer `takeover`.
    pub speaker_takeover: bool,
    /// Who may take the speaker from a speaker who is there (when `speaker_takeover` is false).
    pub takeover: Takeover,
    /// How long an ended or expired dictation is kept while the host has not acked all its
    /// events ([`crate::Hub::ack`]); 0: not kept, as in 1.0.
    pub commit_hold_ms: u64,
    /// The profiles a client may open, by name.
    pub profiles: BTreeMap<String, Profile>,
    /// Where clients should cut their sound.
    pub cutting: CuttingHints,
}

/// A limit's allowed range and the reason for its default.
struct Range {
    name: &'static str,
    min: u64,
    max: u64,
}

/// Default dictations at once: 100 was the target for an ordinary 4-core server (DESIGN.md).
pub const DICTATIONS_MAX_DEFAULT: u64 = 100;
/// Default total sound: 100 dictations with 60 s each of the core's default room.
pub const KEPT_SOUND_MS_TOTAL_MAX_DEFAULT: u64 = 6_000_000;
/// Default sessions per dictation: a speaker, an editor and a few viewers.
pub const SESSIONS_MAX_DEFAULT: u64 = 8;
/// Default dictations per principal: a person dictates one thing at a time, and a few left
/// waiting for a resume must not use up the hub; a service that opens for many people needs a
/// higher value.
pub const DICTATIONS_PER_PRINCIPAL_MAX_DEFAULT: u64 = 16;
/// Default sessions per principal: a speaker, an editor and viewers on each of a few
/// dictations, with room for sessions that are being replaced by a resume.
pub const SESSIONS_PER_PRINCIPAL_MAX_DEFAULT: u64 = 64;
/// Default queue: about 20 s of live words and events at their usual pace.
pub const QUEUE_MESSAGES_MAX_DEFAULT: u64 = 1024;
/// Default resume: a few minutes of dictation; a longer gap is quicker as a snapshot.
pub const RESUME_EVENTS_MAX_DEFAULT: u64 = 512;
/// Default wait for a client: long enough for a phone to change networks, short enough that
/// spoken text is not kept for long.
pub const RESUME_SECONDS_DEFAULT: u64 = 120;

impl Default for HubSettings {
    fn default() -> HubSettings {
        HubSettings {
            dictations_max: DICTATIONS_MAX_DEFAULT,
            kept_sound_ms_total_max: KEPT_SOUND_MS_TOTAL_MAX_DEFAULT,
            sessions_max: SESSIONS_MAX_DEFAULT,
            dictations_per_principal_max: DICTATIONS_PER_PRINCIPAL_MAX_DEFAULT,
            sessions_per_principal_max: SESSIONS_PER_PRINCIPAL_MAX_DEFAULT,
            queue_messages_max: QUEUE_MESSAGES_MAX_DEFAULT,
            resume_events_max: RESUME_EVENTS_MAX_DEFAULT,
            resume_seconds: RESUME_SECONDS_DEFAULT,
            speaker_takeover: false,
            takeover: Takeover::SameCaller,
            commit_hold_ms: 0,
            profiles: BTreeMap::new(),
            cutting: CuttingHints {
                pause_ms: 600,
                part_ms_min: 300,
                part_ms_soft_max: 8_000,
            },
        }
    }
}

impl HubSettings {
    /// The names of values out of their range; empty when all fit.
    #[must_use]
    pub fn problems(&self) -> Vec<&'static str> {
        let ranges = [
            (self.dictations_max, range("dictations_max", 1, 100_000)),
            (
                self.kept_sound_ms_total_max,
                range("kept_sound_ms_total_max", 1, 1_000_000_000_000),
            ),
            (self.sessions_max, range("sessions_max", 1, 1_000)),
            (
                self.dictations_per_principal_max,
                range("dictations_per_principal_max", 1, 100_000),
            ),
            (
                self.sessions_per_principal_max,
                range("sessions_per_principal_max", 1, 1_000_000),
            ),
            (
                self.queue_messages_max,
                range("queue_messages_max", 16, 1_048_576),
            ),
            (
                self.resume_events_max,
                range("resume_events_max", 0, 1_048_576),
            ),
            (self.resume_seconds, range("resume_seconds", 0, 86_400)),
        ];
        let mut problems: Vec<&'static str> = ranges
            .iter()
            .filter(|(value, range)| *value < range.min || *value > range.max)
            .map(|(_value, range)| range.name)
            .collect();
        // Half the queue is left for what happens while the client reads its first messages.
        if self.resume_events_max > self.queue_messages_max.checked_div(2).unwrap_or(0) {
            problems.push("resume_events_max <= queue_messages_max / 2");
        }
        problems
    }

    /// The wait for a client, in milliseconds.
    pub(crate) const fn resume_ms(&self) -> u64 {
        self.resume_seconds.saturating_mul(1000)
    }
}

/// A range.
const fn range(name: &'static str, min: u64, max: u64) -> Range {
    Range { name, min, max }
}

/// What a client needs to know before it opens a dictation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Description {
    /// The profiles a client may open.
    pub profiles: Vec<ProfileDescription>,
    /// How long a dictation waits for a client that lost its connection; 0: it does not.
    pub resume_seconds: u64,
    /// Messages a session's queue holds before the session is closed as too slow.
    pub queue_messages_max: u64,
    /// Where to cut sound into parts.
    pub cutting: CuttingHints,
}

/// One profile, as a client sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileDescription {
    /// Its name.
    pub name: String,
    /// The codes of its languages.
    pub languages: Vec<String>,
    /// The language it starts in.
    pub language: String,
    /// Samples per second of mono 16-bit sound.
    pub sample_rate: SampleRate,
    /// The longest part; the engine cuts it there.
    pub part_ms_max: u64,
    /// Whether the client must keep its sound and send it again when asked.
    pub keeps_sound: bool,
}

impl HubSettings {
    /// The description of these settings.
    #[must_use]
    pub fn describe(&self) -> Description {
        let profiles = self
            .profiles
            .iter()
            .map(|(name, profile)| ProfileDescription {
                name: name.clone(),
                languages: profile.languages.clone(),
                language: profile.settings.starting_language().to_owned(),
                sample_rate: profile.settings.sample_rate(),
                part_ms_max: profile.settings.limits().part_ms_max,
                keeps_sound: profile.settings.keeps_sound(),
            })
            .collect();
        Description {
            profiles,
            resume_seconds: self.resume_seconds,
            queue_messages_max: self.queue_messages_max,
            cutting: self.cutting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVER-011
    #[test]
    fn the_defaults_fit_and_values_out_of_range_are_named() {
        assert_eq!(HubSettings::default().problems(), Vec::<&str>::new());
        let settings = HubSettings {
            dictations_max: 0,
            queue_messages_max: 8,
            ..HubSettings::default()
        };
        assert_eq!(
            settings.problems(),
            vec![
                "dictations_max",
                "queue_messages_max",
                "resume_events_max <= queue_messages_max / 2"
            ]
        );
    }
}
