//! The recognisers of the binary's dictations, from the config file. A native recogniser is one
//! supervised worker process with its model, shared by every dictation and hearing one clip at a
//! time; an HTTP recogniser is made for each dictation from its settings; a scripted one hears
//! the same words in every part, to try the server without a model.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use shruti_core::{RecogniserNo, Settings, fnv1a};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{
    HearFailure, HearUnvoiced, Heard, HeardTimed, HttpJsonRecogniser, HttpJsonSettings,
    HttpRecogniser, HttpSettings, Listen, Recognise, Request, SystemClock, TraceSource, World,
};
use shruti_native::{NativeRecogniser, Supervision, WorkerCommand};
use shruti_server::{DictationId, Worlds};

use crate::metrics::Metrics;
use crate::placers;
use crate::profiles::ProfilePlan;

mod gates;

use gates::{LiveGate, quiet, silent_answer};

/// How a native worker is started: program, arguments, environment, start budget.
pub type NativeParts = (
    PathBuf,
    Vec<String>,
    BTreeMap<String, String>,
    Option<Duration>,
);

/// A recogniser as the config describes it, not started.
#[derive(Clone, Debug)]
pub enum MakerPlan {
    /// A worker process.
    Native(WorkerCommand, Option<Duration>, bool),
    /// A server of the Whisper-style transcription interface.
    Http(HttpSettings, bool),
    /// Any server that takes a WAV file and answers JSON.
    HttpJson(Box<HttpJsonSettings>, bool),
    /// These words, part after part, then the last again.
    Scripted(Vec<String>, bool),
    /// Setu's router over other recognisers.
    Setu(Box<crate::setu::SetuPlan>, bool),
    /// One of Setu's providers (Scribe, Deepgram, OpenRouter).
    Provider(Box<crate::providers::ProviderPlan>, bool),
    /// A streaming recogniser, for the live pass only: it always reads live words.
    Streamer(Box<crate::streamers::StreamerPlan>),
}

impl MakerPlan {
    /// A native recogniser's plan; `live` when it reads live words.
    #[must_use]
    pub fn native((program, arguments, environment, start): NativeParts, live: bool) -> MakerPlan {
        let mut command = WorkerCommand::new(program, &[]);
        command.arguments = arguments.into_iter().map(OsString::from).collect();
        command.environment = environment
            .into_iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect();
        MakerPlan::Native(command, start, live)
    }

    /// Whether it reads live words for profiles that show them.
    #[must_use]
    pub const fn live(&self) -> bool {
        match self {
            MakerPlan::Native(_, _, live)
            | MakerPlan::Http(_, live)
            | MakerPlan::HttpJson(_, live)
            | MakerPlan::Scripted(_, live)
            | MakerPlan::Setu(_, live)
            | MakerPlan::Provider(_, live) => *live,
            MakerPlan::Streamer(_) => true,
        }
    }

    /// Starts it: a native worker starts loading its model now.
    #[must_use]
    pub fn start(&self) -> Maker {
        match self {
            MakerPlan::Native(command, start, _live) => {
                let mut supervision = Supervision::default();
                if let Some(budget) = start {
                    supervision.start_budget = *budget;
                }
                let recogniser = NativeRecogniser::start(command.clone(), supervision);
                Maker::Native(Arc::new(Mutex::new(recogniser)))
            }
            MakerPlan::Http(settings, _live) => Maker::Http(settings.clone()),
            MakerPlan::HttpJson(settings, _live) => Maker::HttpJson(settings.clone()),
            MakerPlan::Scripted(text, _live) => Maker::Scripted(text.clone()),
            MakerPlan::Setu(plan, _live) => Maker::Setu(Box::new(crate::setu::start(plan))),
            MakerPlan::Provider(plan, _live) => Maker::Provider(plan.clone()),
            MakerPlan::Streamer(plan) => Maker::Streamer(plan.start().map(Box::new)),
        }
    }
}

/// Whom a recogniser is made for: the dictation, when known, and its owner's tenant.
pub type Who<'a> = (Option<&'a DictationId>, Option<&'a str>);

/// Makes a dictation's recogniser of one name.
pub enum Maker {
    /// A running worker, shared.
    Native(Arc<Mutex<NativeRecogniser>>),
    /// HTTP settings; a recogniser per dictation.
    Http(HttpSettings),
    /// JSON recogniser settings; a recogniser per dictation.
    HttpJson(Box<HttpJsonSettings>),
    /// Fixed words, part after part.
    Scripted(Vec<String>),
    /// Setu's router: its members, started, how it chooses, and its spend book.
    Setu(Box<crate::setu::SetuMaker>),
    /// One of Setu's providers; a recogniser per dictation.
    Provider(Box<crate::providers::ProviderPlan>),
    /// A streamer shared by every dictation's live pass; `None` when it could not be made.
    Streamer(Option<Box<crate::live_feed::LiveStreamer>>),
}

impl Maker {
    /// Its native workers, a router's members' included, added to `found`.
    fn natives_into(&self, found: &mut Vec<Arc<Mutex<NativeRecogniser>>>) {
        match self {
            Maker::Native(shared) => found.push(Arc::clone(shared)),
            Maker::Setu(router) => {
                for (_name, _keyterms, member) in &router.members {
                    member.natives_into(found);
                }
            }
            Maker::Http(_)
            | Maker::HttpJson(_)
            | Maker::Scripted(_)
            | Maker::Provider(_)
            | Maker::Streamer(_) => {}
        }
    }

    /// A recogniser for one dictation; an HTTP recogniser sends a hash of the dictation's id
    /// ([`idempotency_name`]) as the start of its `Idempotency-Key`, and the dictation's
    /// `traceparent` from `trace` ([`crate::nadi`]).
    fn make(
        &self,
        (dictation, tenant): Who<'_>,
        trace: Option<&TraceSource>,
    ) -> Box<dyn Recognise + Send> {
        match self {
            Maker::Native(shared) => Box::new(SharedNative(Arc::clone(shared))),
            Maker::Http(settings) => match HttpRecogniser::new(settings.clone()) {
                Ok(mut recogniser) => {
                    let name = dictation.map(idempotency_name);
                    recogniser.set_trace(trace.cloned());
                    match recogniser.set_dictation_id(name.as_deref()) {
                        Ok(()) => Box::new(recogniser),
                        Err(_unusable) => Box::new(Unavailable),
                    }
                }
                Err(_unusable) => Box::new(Unavailable),
            },
            Maker::HttpJson(settings) => match HttpJsonRecogniser::new((**settings).clone()) {
                Ok(recogniser) => Box::new(recogniser),
                Err(_unusable) => Box::new(Unavailable),
            },
            Maker::Scripted(lines) => {
                let script = lines.iter().map(|line| Scripted::text(line)).collect();
                Box::new(ScriptedRecogniser::new(script))
            }
            Maker::Provider(plan) => plan.make(),
            // A streamer hears no clip: it is for the live pass only.
            Maker::Streamer(_) => Box::new(Unavailable),
            Maker::Setu(router) => {
                let each = |member: &Maker| member.make((dictation, tenant), trace);
                crate::setu::make(router, tenant, &each).unwrap_or_else(|| Box::new(Unavailable))
            }
        }
    }
}

/// What an HTTP recogniser sends for a dictation at the start of its `Idempotency-Key`: a hash
/// of the dictation's id as 16 hexadecimal digits, never the id itself, as whoever knows the id
/// may ask to attach to the dictation. The same id gives the same name after a restart, so a
/// request made again after a crash is still known as the same.
#[must_use]
pub fn idempotency_name(dictation: &DictationId) -> String {
    let mut bytes = IDEMPOTENCY_DOMAIN.to_vec();
    bytes.extend_from_slice(dictation.as_str().as_bytes());
    format!("{:016x}", fnv1a(&bytes))
}

/// What the hash of [`idempotency_name`] begins with, so it is not the hash of the id alone.
const IDEMPOTENCY_DOMAIN: &[u8] = b"shruti-idempotency-key\0";

/// The worlds of the binary's dictations.
pub struct ConfigWorlds {
    makers: BTreeMap<String, Maker>,
    live: Option<String>,
    profiles: Vec<ProfilePlan>,
    metrics: Arc<Metrics>,
    spool: Option<Arc<crate::forward::Spool>>,
    hooks: Option<Arc<crate::hooks::HttpHooks>>,
    marks: Option<Arc<crate::marks::Marks>>,
}

impl ConfigWorlds {
    /// Worlds from started recognisers, each with whether it reads live words.
    #[must_use]
    pub fn new(
        makers: BTreeMap<String, (Maker, bool)>,
        profiles: Vec<ProfilePlan>,
        metrics: Arc<Metrics>,
    ) -> ConfigWorlds {
        let live = makers
            .iter()
            .find(|(_name, (_maker, live))| *live)
            .map(|(name, _maker)| name.clone());
        let makers: BTreeMap<String, Maker> = makers
            .into_iter()
            .map(|(name, (maker, _live))| (name, maker))
            .collect();
        for (name, maker) in &makers {
            if let Maker::Setu(router) = maker {
                metrics.watch_spend(name, router.book.clone());
            }
            if let Maker::Streamer(Some(streamer)) = maker {
                metrics.watch_spend(name, streamer.book().clone());
            }
        }
        ConfigWorlds {
            makers,
            live,
            profiles,
            metrics,
            spool: None,
            hooks: None,
            marks: None,
        }
    }

    /// Adds each dictation's key terms from the host's vocabulary hook to the recognisers' word
    /// lists.
    #[must_use]
    pub fn with_hooks(mut self, hooks: Option<Arc<crate::hooks::HttpHooks>>) -> ConfigWorlds {
        self.hooks = hooks;
        self
    }

    /// Forwards heard sound to the host for profiles that ask (`forward_sound`).
    #[must_use]
    pub fn with_spool(mut self, spool: Option<Arc<crate::forward::Spool>>) -> ConfigWorlds {
        self.spool = spool;
        self
    }

    /// Keeps the digest of each heard part's samples (`soundSha256`) in these marks, which the
    /// server adds to the part's phrase: give the same marks to
    /// [`crate::served::Served::with_marks`].
    #[must_use]
    pub fn with_marks(mut self, marks: Option<Arc<crate::marks::Marks>>) -> ConfigWorlds {
        self.marks = marks;
        self
    }

    /// A recogniser of this name for one dictation, its hearings counted.
    fn metered(&self, name: &str, who: Who<'_>) -> Option<Box<dyn Recognise + Send>> {
        self.metered_for(name, who, None)
    }

    /// As [`ConfigWorlds::metered`], keeping each heard part's sound for the host when its
    /// profile forwards sound.
    fn metered_for(
        &self,
        name: &str,
        who: Who<'_>,
        forward: Option<&crate::forward::ForwardPlan>,
    ) -> Option<Box<dyn Recognise + Send>> {
        let maker = self.makers.get(name)?;
        let dictation = who.0;
        let tee = match (&self.spool, dictation, forward) {
            (Some(spool), Some(dictation), Some(plan)) => {
                Some((Arc::clone(spool), dictation.clone(), plan.clone()))
            }
            _ => None,
        };
        let vocabulary = match (&self.hooks, dictation) {
            (Some(hooks), Some(dictation)) => Some((Arc::clone(hooks), dictation.clone())),
            _ => None,
        };
        let sound = self.marks.clone().zip(dictation.cloned());
        let trace =
            dictation.map(|dictation| crate::nadi::trace_source(&self.metrics, dictation.as_str()));
        Some(Box::new(Metered {
            name: name.to_owned(),
            inner: maker.make(who, trace.as_ref()),
            metrics: Arc::clone(&self.metrics),
            tee,
            vocabulary,
            sound,
            skip_silent: matches!(maker, Maker::Setu(router) if router.skip_silent),
        }))
    }

    /// The world of a dictation, with its id when known.
    fn world(&self, who: Who<'_>, settings: &Settings) -> World {
        let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        let named = (0..=u16::MAX).map_while(|number| settings.recogniser(RecogniserNo(number)));
        let forward = self
            .profiles
            .iter()
            .find(|profile| profile.settings == *settings)
            .and_then(|profile| profile.forward.as_ref());
        for recogniser in named {
            if let Some(metered) = self.metered_for(recogniser.name(), who, forward) {
                let _none = recognisers.insert(recogniser.name().to_owned(), metered);
            }
        }
        let profile = self
            .profiles
            .iter()
            .find(|profile| profile.settings == *settings);
        let mut world = World::new(recognisers, Box::new(SystemClock::new()));
        if settings.live_words() {
            self.live_into(&mut world, who);
        }
        world.place = profile.and_then(placers::place);
        world.hear_unvoiced = profile.map_or(HearUnvoiced::Ask, |profile| profile.hear_unvoiced);
        world
    }

    /// The live pass of a dictation's world: a streamer's feed, or the live recogniser behind
    /// the kill switch.
    fn live_into(&self, world: &mut World, who: Who<'_>) {
        let Some(name) = self.live.as_ref() else {
            return;
        };
        if let Some(Maker::Streamer(streamer)) = self.makers.get(name) {
            world.listen = streamer.as_ref().map(|streamer| -> Box<dyn Listen> {
                Box::new(streamer.listen(Arc::clone(&self.metrics), who.1))
            });
            return;
        }
        world.live = self
            .metered(name, who)
            .map(|inner| -> Box<dyn Recognise + Send> {
                Box::new(LiveGate {
                    inner,
                    metrics: Arc::clone(&self.metrics),
                })
            });
    }
}

impl ConfigWorlds {
    /// The native workers, to wait until their models are loaded.
    #[must_use]
    pub fn natives(&self) -> Vec<Arc<Mutex<NativeRecogniser>>> {
        let mut found = Vec::new();
        for maker in self.makers.values() {
            maker.natives_into(&mut found);
        }
        found
    }
}

impl Worlds for ConfigWorlds {
    fn make(&self, settings: &Settings) -> World {
        self.world((None, None), settings)
    }

    fn make_for(&self, dictation: &DictationId, settings: &Settings) -> World {
        self.world((Some(dictation), None), settings)
    }

    fn make_owned(
        &self,
        dictation: &DictationId,
        owner: Option<&str>,
        settings: &Settings,
    ) -> World {
        // The owner is the hooks' principal (with its tenant) and the person, joined by NUL.
        let principal = owner.map(|owner| {
            owner
                .split_once('\u{0}')
                .map_or(owner, |(principal, _)| principal)
        });
        let tenant = principal.and_then(|principal| crate::hooks::split(principal).1);
        self.world((Some(dictation), tenant), settings)
    }
}

/// A shared worker as one dictation's recogniser: one clip at a time for all of them.
struct SharedNative(Arc<Mutex<NativeRecogniser>>);

impl SharedNative {
    /// The worker, for one clip.
    fn worker(&self) -> MutexGuard<'_, NativeRecogniser> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Recognise for SharedNative {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.worker().hear(request)
    }

    fn hear_keyed(&mut self, request: &Request<'_>, key: u64) -> Result<HeardTimed, HearFailure> {
        self.worker().hear_keyed(request, key)
    }
}

/// A dictation's recogniser whose every hearing is counted and timed, by its name only.
struct Metered {
    name: String,
    inner: Box<dyn Recognise + Send>,
    metrics: Arc<Metrics>,
    /// The spool, dictation and sink that keep each heard part's sound for the host.
    tee: Option<(
        Arc<crate::forward::Spool>,
        DictationId,
        crate::forward::ForwardPlan,
    )>,
    /// The host's vocabulary hook and the dictation, for its key terms.
    vocabulary: Option<(Arc<crate::hooks::HttpHooks>, DictationId)>,
    /// The marks and the dictation that keep each heard part's digest (`soundSha256`).
    sound: Option<(Arc<crate::marks::Marks>, DictationId)>,
    /// Whether a part without speech-like sound is answered empty without a call.
    skip_silent: bool,
}

impl Metered {
    /// Counts one hearing.
    fn count<T>(&self, heard: &Result<T, HearFailure>, began: Instant) {
        let outcome = match heard {
            Ok(_) => "answered",
            Err(HearFailure::EmptyClip) => "emptyClip",
            Err(HearFailure::Refused) => "refused",
            Err(HearFailure::Unavailable) => "unavailable",
            Err(HearFailure::TimedOut) => "timedOut",
            Err(HearFailure::Crashed) => "crashed",
            Err(HearFailure::Broken) => "broken",
            Err(HearFailure::Error) => "error",
            Err(HearFailure::BudgetSpent) => "budgetSpent",
            Err(_) => "other",
        };
        self.metrics.heard(&self.name, outcome, began.elapsed());
    }
}

impl Metered {
    /// The request's word list with the dictation's key terms from the host added (empty when
    /// there are none to add).
    fn with_terms(&self, request: &Request<'_>) -> Vec<String> {
        let Some((hooks, dictation)) = &self.vocabulary else {
            return Vec::new();
        };
        let trace = self.metrics.nadi().traceparent(dictation.as_str());
        let extra = hooks.vocabulary_traced(dictation.as_str(), trace.as_deref());
        if extra.is_empty() {
            return Vec::new();
        }
        request
            .words
            .iter()
            .chain(extra.iter().filter(|word| !request.words.contains(word)))
            .take(crate::hooks::VOCABULARY_WORDS_MAX)
            .cloned()
            .collect()
    }
}

impl Recognise for Metered {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        let began = Instant::now();
        let heard = self.inner.hear(request);
        self.count(&heard, began);
        heard
    }

    fn hear_keyed(&mut self, request: &Request<'_>, key: u64) -> Result<HeardTimed, HearFailure> {
        let began = Instant::now();
        if let (Some((marks, dictation)), Some(part)) = (&self.sound, request.part) {
            let digest = crate::marks::sound_sha256(request.sound);
            marks.heard(dictation.as_str(), part.0, digest);
        }
        let heard = if self.skip_silent && quiet(request.sound) {
            // A part without speech-like sound is not sent to the recogniser at all: it costs a
            // paid call and can only come back empty or invented. It is answered empty here, so
            // the core ends it as silence, or as not understood when the client heard a voice.
            self.metrics
                .heard(&self.name, "silentSkipped", began.elapsed());
            Ok(silent_answer())
        } else {
            let merged = self.with_terms(request);
            let mut with_terms = *request;
            if !request.voiced || quiet(request.sound) {
                // A word list on a near-silent clip is how a recogniser comes to "hear" its
                // terms in the silence: a part the client heard no voice in, or a quiet part,
                // is heard with none, neither the profile's nor the host's key terms.
                with_terms.words = &[];
            } else if !merged.is_empty() {
                with_terms.words = &merged;
            }
            let heard = self.inner.hear_keyed(&with_terms, key);
            self.count(&heard, began);
            heard
        };
        if let (Some((spool, dictation, plan)), Some(part)) = (&self.tee, request.part) {
            let trace = self.metrics.nadi().traceparent(dictation.as_str());
            spool.keep_traced(
                (dictation, part.0),
                (request.sound, request.sample_rate.0),
                (plan, trace),
            );
        }
        heard
    }
}

/// A recogniser that could not be made: every clip fails as unavailable.
struct Unavailable;

impl Recognise for Unavailable {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        shruti_hear::refuse_empty(request)?;
        Err(HearFailure::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{DurationMs, PartNo, SampleRate};

    // covers: REQ-SERVE-054
    #[test]
    fn a_part_without_speech_like_sound_is_never_sent_to_the_recogniser() {
        let inner =
            ScriptedRecogniser::new(vec![Scripted::text("invented"), Scripted::text("said")]);
        let calls = inner.calls();
        let mut metered = Metered {
            name: "accurate".to_owned(),
            inner: Box::new(inner),
            metrics: Arc::new(Metrics::new()),
            tee: None,
            vocabulary: None,
            sound: None,
            skip_silent: true,
        };
        // Room noise: a few frames over the level, far fewer than one in twenty.
        let mut room = vec![20_i16; 32_000];
        room.iter_mut().take(640).for_each(|sample| *sample = 900);
        let request = Request::new(&room, SampleRate(16_000), "en", DurationMs(2_000));
        let silent = metered.hear_keyed(&request, 1).unwrap();
        assert_eq!(silent.heard.text.as_str(), "");
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no call for silence"
        );
        // Quiet speech: most frames just over the level.
        let quiet_speech: Vec<i16> = (0..32_000)
            .map(|n| if n % 2 == 0 { 260 } else { -260 })
            .collect();
        let request = Request::new(&quiet_speech, SampleRate(16_000), "en", DurationMs(2_000));
        assert!(metered.hear_keyed(&request, 2).is_ok());
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "speech is heard"
        );
    }

    /// A recogniser that keeps the size of each request's word list.
    struct Lists(Arc<Mutex<Vec<usize>>>);

    impl Recognise for Lists {
        fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
            self.0.lock().unwrap().push(request.words.len());
            Ok(silent_answer().heard)
        }
    }

    // covers: REQ-SERVE-057
    #[test]
    fn a_part_without_a_voice_is_heard_with_no_word_list_however_loud() {
        let lists = Arc::new(Mutex::new(Vec::new()));
        let mut metered = Metered {
            name: "accurate".to_owned(),
            inner: Box::new(Lists(Arc::clone(&lists))),
            metrics: Arc::new(Metrics::new()),
            tee: None,
            vocabulary: None,
            sound: None,
            skip_silent: false,
        };
        let words = vec!["turbine".to_owned(), "flange".to_owned()];
        let quiet_speech: Vec<i16> = (0..32_000)
            .map(|n| if n % 2 == 0 { 260 } else { -260 })
            .collect();
        let mut request = Request::new(&quiet_speech, SampleRate(16_000), "en", DurationMs(2_000));
        request.words = &words;
        assert!(metered.hear_keyed(&request, 1).is_ok());
        request.voiced = false;
        assert!(metered.hear_keyed(&request, 2).is_ok());
        assert_eq!(
            *lists.lock().unwrap(),
            vec![2, 0],
            "quiet speech gets the list"
        );
    }

    // covers: REQ-SERVE-050
    #[test]
    fn each_heard_part_keeps_the_digest_of_its_samples_the_same_in_any_dictation() {
        let marks = Arc::new(crate::marks::Marks::default());
        let scripted = Maker::Scripted(vec!["one".to_owned()]);
        let makers = BTreeMap::from([("stand-in".to_owned(), (scripted, false))]);
        let worlds = ConfigWorlds::new(makers, Vec::new(), Arc::new(Metrics::new()))
            .with_marks(Some(Arc::clone(&marks)));
        let sound: Vec<i16> = (0..1_600_i16).collect();
        let old = DictationId::parse("d-old").unwrap();
        let new = DictationId::parse("d-new").unwrap();
        for (dictation, part) in [(&old, 4), (&new, 0)] {
            let mut recogniser = worlds.metered("stand-in", (Some(dictation), None)).unwrap();
            let mut request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(1_000));
            request.part = Some(PartNo(part));
            assert!(recogniser.hear_keyed(&request, 7).is_ok());
        }
        let digest = |id: &str, part| marks.of(id, part).and_then(|mark| mark.sound_sha256);
        assert_eq!(digest("d-old", 4), Some(crate::marks::sound_sha256(&sound)));
        assert_eq!(digest("d-new", 0), digest("d-old", 4), "a part sent again");
        let mut live = worlds.metered("stand-in", (Some(&new), None)).unwrap();
        let request = Request::new(&sound[..800], SampleRate(16_000), "en", DurationMs(1_000));
        assert!(live.hear(&request).is_ok());
        assert_eq!(
            digest("d-new", 0),
            digest("d-old", 4),
            "live words keep no digest"
        );
    }

    // covers: REQ-SERVE-043
    #[test]
    fn the_live_kill_switch_stops_sending_at_once_and_starts_again() {
        let metrics = Arc::new(Metrics::new());
        let inner = ScriptedRecogniser::new(vec![Scripted::text("one"), Scripted::text("two")]);
        let calls = inner.calls();
        let mut gate = LiveGate {
            inner: Box::new(inner),
            metrics: Arc::clone(&metrics),
        };
        let sound = [500_i16; 1_600];
        let request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(1_000));
        assert!(gate.hear(&request).is_ok());
        metrics.stop_live(true);
        assert_eq!(gate.hear(&request).err(), Some(HearFailure::BudgetSpent));
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "nothing sent while stopped"
        );
        metrics.stop_live(false);
        assert!(gate.hear(&request).is_ok());
    }
}
