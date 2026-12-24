//! A hub made only of test doubles: a fake clock, a journal in memory, counting ids, an access
//! list the test changes, and a scripted recogniser that hears the same words in every part. The
//! contract suite runs on it, and so can a transport's own tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use shruti_core::{
    Answer, FieldDraft, FieldId, Focus, Frame, LanguageDraft, LayoutDraft, PartNo, RecogniserDraft,
    SampleOffset, Samples, Script, Settings, SettingsDraft, TimeMs,
};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{Clock, FakeClock, Recognise, World};

use crate::hub::{Hub, HubParts, Worlds};
use crate::id::CountingIds;
use crate::journal::{Journal, MemoryJournal};
use crate::message::{ClientCommand, ClientMessage, SendError};
use crate::recovery::Recovery;
use crate::role::{Ask, Authorise, Caller, Role};
use crate::session::Session;
use crate::settings::{HubSettings, Profile};

/// The profile every fixture offers.
pub const PROFILE: &str = "notes";
/// The words the scripted recogniser hears in every part.
pub const HEARD: &str = "valve two is closed";
/// Samples in one part the helpers send: one second.
pub const PART_SAMPLES: u64 = 16_000;
/// The fixture's wait for clients.
pub const RESUME_SECONDS: u64 = 60;

/// Who may have which role; clones share the list.
#[derive(Clone, Debug, Default)]
pub struct AccessList {
    rights: Arc<Mutex<BTreeSet<(String, Role)>>>,
    delegates: Arc<Mutex<BTreeSet<String>>>,
}

impl AccessList {
    /// Lets a caller have a role.
    pub fn allow(&self, principal: &str, role: Role) {
        let mut rights = self.rights.lock().unwrap_or_else(PoisonError::into_inner);
        let _new = rights.insert((principal.to_owned(), role));
    }

    /// Lets a caller act for other people.
    pub fn allow_delegation(&self, principal: &str) {
        let mut delegates = self
            .delegates
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _new = delegates.insert(principal.to_owned());
    }

    /// Withdraws only a caller's right to act for other people.
    pub fn withdraw_delegation(&self, principal: &str) {
        let mut delegates = self
            .delegates
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _was = delegates.remove(principal);
    }

    /// Withdraws every right of a caller.
    pub fn withdraw(&self, principal: &str) {
        let mut rights = self.rights.lock().unwrap_or_else(PoisonError::into_inner);
        rights.retain(|(name, _role)| name != principal);
        let mut delegates = self
            .delegates
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _was = delegates.remove(principal);
    }
}

impl Authorise for AccessList {
    fn allows(&self, caller: &Caller, ask: &Ask<'_>) -> bool {
        let role = match ask {
            Ask::Open { role, .. } | Ask::Attach { role, .. } | Ask::Send { role, .. } => *role,
            Ask::Delegate { .. } => {
                let delegates = self
                    .delegates
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                return delegates.contains(&caller.principal);
            }
        };
        let rights = self.rights.lock().unwrap_or_else(PoisonError::into_inner);
        rights.contains(&(caller.principal.clone(), role))
    }
}

/// Every dictation hears [`HEARD`] in every part, with one recogniser named `local`.
struct ScriptedWorlds;

impl Worlds for ScriptedWorlds {
    fn make(&self, _settings: &Settings) -> World {
        let recogniser = ScriptedRecogniser::new(vec![Scripted::text(HEARD)]);
        let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        let _none = recognisers.insert("local".to_owned(), Box::new(recogniser));
        World {
            recognisers,
            live: None,
            place: None,
            clock: Box::new(FakeClock::default()),
        }
    }
}

/// A hub of test doubles, and the handles a test needs.
pub struct Fixture {
    /// The hub.
    pub hub: Hub,
    /// Its clock.
    pub clock: FakeClock,
    /// Its journal; a clone shares the records.
    pub journal: MemoryJournal,
    /// Who may do what.
    pub access: AccessList,
    /// What the hub found in its journal when it started.
    pub recovery: Recovery,
}

/// The profile [`PROFILE`]: English, one recogniser, one field, no live words and no placement,
/// and a client that keeps its sound.
///
/// # Errors
///
/// Never, for these settings; the type says what `Profile::from_draft` can say.
pub fn profile() -> Result<Profile, Vec<shruti_core::SettingsProblem>> {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("local")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        keeps_sound: true,
        live_words: false,
        placement: false,
        ..SettingsDraft::default()
    };
    Profile::from_draft(&draft)
}

/// Hub settings for tests: the profile, small queues, a wait of [`RESUME_SECONDS`].
#[must_use]
pub fn hub_settings() -> HubSettings {
    let mut profiles = BTreeMap::new();
    if let Ok(profile) = profile() {
        let _none = profiles.insert(PROFILE.to_owned(), profile);
    }
    HubSettings {
        queue_messages_max: 64,
        resume_events_max: 16,
        resume_seconds: RESUME_SECONDS,
        profiles,
        ..HubSettings::default()
    }
}

impl Fixture {
    /// A hub with these settings on a new journal, its clock at 1000.
    ///
    /// # Errors
    ///
    /// The names of settings out of range.
    pub fn new(settings: HubSettings) -> Result<Fixture, Vec<&'static str>> {
        let clock = FakeClock::at(TimeMs(1_000));
        Fixture::on(settings, MemoryJournal::new(), clock)
    }

    /// A new hub on this journal and clock, as after a crash of the one before.
    ///
    /// # Errors
    ///
    /// The names of settings out of range.
    pub fn on(
        settings: HubSettings,
        journal: MemoryJournal,
        clock: FakeClock,
    ) -> Result<Fixture, Vec<&'static str>> {
        Fixture::with_journal(settings, Box::new(journal.clone()), clock, journal)
    }

    /// A hub on any journal; `memory` is what [`Fixture::journal`] shows.
    ///
    /// # Errors
    ///
    /// The names of settings out of range.
    pub fn with_journal(
        settings: HubSettings,
        journal: Box<dyn Journal>,
        clock: FakeClock,
        memory: MemoryJournal,
    ) -> Result<Fixture, Vec<&'static str>> {
        let access = AccessList::default();
        let mut parts = HubParts::new(
            settings,
            Box::new(ScriptedWorlds),
            Box::new(CountingIds::new("d")),
        );
        parts.journal = journal;
        parts.clock = Arc::new(clock.clone());
        parts.authorise = Arc::new(access.clone());
        let (hub, recovery) = Hub::start(parts)?;
        Ok(Fixture {
            hub,
            clock,
            journal: memory,
            access,
            recovery,
        })
    }

    /// The moment now.
    #[must_use]
    pub fn now(&self) -> TimeMs {
        self.clock.now()
    }
}

/// The sound of one part: [`PART_SAMPLES`] samples at offset 0.
#[must_use]
pub fn frame(part: u32) -> ClientCommand {
    ClientCommand::Sound(Frame {
        part: PartNo(part),
        part_start: part_start(part),
        offset: Samples(0),
        pcm: vec![1; 16_000],
    })
}

/// The cut of one part.
#[must_use]
pub fn cut(part: u32) -> ClientCommand {
    ClientCommand::Cut {
        part: PartNo(part),
        part_start: part_start(part),
        length: Samples(PART_SAMPLES),
        voiced: true,
    }
}

/// Where a part starts: parts follow each other without a pause.
#[must_use]
pub fn part_start(part: u32) -> SampleOffset {
    SampleOffset(u64::from(part).saturating_mul(PART_SAMPLES))
}

/// Sends a part's sound and its cut, with asks `2 * part + 1` and `2 * part + 2`; the answers.
///
/// # Errors
///
/// The first message not taken.
pub fn say(session: &Session, part: u32) -> Result<(Answer, Answer), SendError> {
    let ask = u64::from(part).saturating_mul(2);
    let sound = session.send(ClientMessage {
        ask: ask.saturating_add(1),
        command: frame(part),
    })?;
    let cut = session.send(ClientMessage {
        ask: ask.saturating_add(2),
        command: cut(part),
    })?;
    Ok((sound, cut))
}

/// The person's cursor moves to the profile's one field.
#[must_use]
pub fn focus_on_notes() -> ClientCommand {
    ClientCommand::Focus(Focus {
        field: Some(FieldId("notes".to_owned())),
        row: 0,
        only: false,
    })
}
