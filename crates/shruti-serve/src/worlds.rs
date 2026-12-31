//! The recognisers of the binary's dictations, from the config file. A native recogniser is one
//! supervised worker process with its model, shared by every dictation and hearing one clip at a
//! time; an HTTP recogniser is made for each dictation from its settings; a scripted one hears
//! the same words in every part, to try the server without a model.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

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
mod metered;

use gates::{LiveGate, quiet, silent_answer};
use metered::Metered;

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
        metrics: &Arc<Metrics>,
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
                // Each member's failures are counted and logged under its own name.
                let each = |name: &str, member: &Maker| -> Box<dyn Recognise + Send> {
                    Box::new(crate::setu::Watched::new(
                        name,
                        member.make((dictation, tenant), trace, metrics),
                        Arc::clone(metrics),
                    ))
                };
                crate::setu::make_named(router, tenant, &each)
                    .unwrap_or_else(|| Box::new(Unavailable))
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
    /// Sankshep's kept packets, when it is enabled.
    sankshep: Option<Arc<crate::sankshep::Sankshep>>,
    /// The speakers' ears, when speakers are on.
    ears: Option<Arc<crate::speakers::Ears>>,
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
            sankshep: None,
            ears: None,
        }
    }

    /// Tells the speakers of each heard part: its recogniser's speaker turns, and its sound
    /// for their sidecar (`[kantha]`).
    #[must_use]
    pub fn with_ears(mut self, ears: Option<Arc<crate::speakers::Ears>>) -> ConfigWorlds {
        self.ears = ears;
        self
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

    /// Gives each heard Sankshep part's Ogg file to the recognisers that accept it and to the
    /// spool, with its `compressedSha256` in the part's marks.
    #[must_use]
    pub fn with_sankshep(
        mut self,
        sankshep: Option<Arc<crate::sankshep::Sankshep>>,
    ) -> ConfigWorlds {
        self.sankshep = sankshep;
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
            dictation: dictation.cloned(),
            inner: maker.make(who, trace.as_ref(), &self.metrics),
            metrics: Arc::clone(&self.metrics),
            tee,
            vocabulary,
            sound,
            compressed: self.sankshep.clone().zip(dictation.cloned()),
            skip_silent: matches!(maker, Maker::Setu(router) if router.skip_silent),
            speakers: self.ears.clone().zip(dictation.cloned()),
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
            dictation: None,
            inner: Box::new(inner),
            metrics: Arc::new(Metrics::new()),
            tee: None,
            vocabulary: None,
            sound: None,
            compressed: None,
            skip_silent: true,
            speakers: None,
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
            dictation: None,
            inner: Box::new(Lists(Arc::clone(&lists))),
            metrics: Arc::new(Metrics::new()),
            tee: None,
            vocabulary: None,
            sound: None,
            compressed: None,
            skip_silent: false,
            speakers: None,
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
    /// Says how long the compressed sound of each request was, if any.
    struct SeesCompressed(Arc<Mutex<Vec<Option<usize>>>>);

    impl Recognise for SeesCompressed {
        fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
            let length = request.compressed.map(|compressed| compressed.bytes.len());
            self.0.lock().unwrap().push(length);
            Ok(silent_answer().heard)
        }
    }

    fn sankshep_with(sound: &[i16]) -> Arc<crate::sankshep::Sankshep> {
        struct Never;
        impl shruti_sankshep_sidecar::Decode for Never {
            fn decode(
                &self,
                _part: shruti_sankshep_sidecar::Part<'_>,
            ) -> Result<Vec<i16>, shruti_sankshep_sidecar::DecodeError> {
                Err(shruti_sankshep_sidecar::DecodeError::Unavailable)
            }
        }
        let sankshep = crate::sankshep::Sankshep::new(Arc::new(Never), 1 << 20);
        let packets = shruti_sankshep_sidecar::fake::encode(sound);
        let kept = crate::sankshep::Kept {
            compressed_sha256: shruti_sankshep_sidecar::ogg::compressed_sha256(&packets),
            sound_sha256: crate::marks::sound_sha256(sound),
            packets: packets.into(),
            pre_skip: 0,
            samples: u32::try_from(sound.len()).unwrap(),
        };
        sankshep.store().keep("d-7", 2, kept);
        Arc::new(sankshep)
    }

    /// A recogniser of dictation `d-7` that keeps digests, forwards to a spool in `folder` and
    /// knows a Sankshep part 2 of `sound`; what it saw and its marks.
    struct Setup {
        metered: Metered,
        seen: Arc<Mutex<Vec<Option<usize>>>>,
        marks: Arc<crate::marks::Marks>,
        sankshep: Arc<crate::sankshep::Sankshep>,
    }

    fn setup(sound: &[i16], folder: &std::path::Path) -> Setup {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let marks = Arc::new(crate::marks::Marks::default());
        let dictation = DictationId::parse("d-7").unwrap();
        let spool = crate::forward::Spool::new(folder.to_owned(), 1 << 20, Duration::from_secs(60));
        let plan = crate::forward::ForwardPlan {
            url: "http://127.0.0.1:9/".to_owned(),
            timeout: Duration::from_millis(10),
            token: None,
        };
        let sankshep = sankshep_with(sound);
        let metered = Metered {
            name: "accurate".to_owned(),
            dictation: None,
            inner: Box::new(SeesCompressed(Arc::clone(&seen))),
            metrics: Arc::new(Metrics::new()),
            tee: Some((Arc::new(spool.unwrap()), dictation.clone(), plan)),
            vocabulary: None,
            sound: Some((Arc::clone(&marks), dictation.clone())),
            compressed: Some((Arc::clone(&sankshep), dictation)),
            skip_silent: false,
            speakers: None,
        };
        Setup {
            metered,
            seen,
            marks,
            sankshep,
        }
    }

    // covers: REQ-SANKSHEP-006, REQ-SANKSHEP-007
    #[test]
    fn a_heard_sankshep_part_offers_its_ogg_file_and_keeps_both_digests() {
        let folder = std::env::temp_dir().join(format!("shruti-metered-{}", std::process::id()));
        let sound: Vec<i16> = (0..3_200)
            .map(|n| if n % 2 == 0 { 900 } else { -900 })
            .collect();
        let mut setup = setup(&sound, &folder);
        let mut request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(2_000));
        request.part = Some(PartNo(2));
        assert!(setup.metered.hear_keyed(&request, 1).is_ok());
        let kept = setup.sankshep.store().get("d-7", 2).unwrap();
        assert_eq!(setup.seen.lock().unwrap()[0], Some(kept.ogg().len()));
        let mark = setup.marks.of("d-7", 2).unwrap();
        assert_eq!(
            mark.compressed_sha256.as_ref(),
            Some(&kept.compressed_sha256)
        );
        assert_eq!(mark.sound_sha256.as_ref(), Some(&kept.sound_sha256));
        assert_eq!(std::fs::read(folder.join("d-7.2.ogg")).unwrap(), kept.ogg());
        let other: Vec<i16> = sound
            .iter()
            .map(|sample| sample.saturating_div(2))
            .collect();
        let mut request = Request::new(&other, SampleRate(16_000), "en", DurationMs(2_000));
        request.part = Some(PartNo(2));
        assert!(setup.metered.hear_keyed(&request, 2).is_ok());
        let seen = setup.seen.lock().unwrap()[1];
        assert_eq!(seen, None, "another clip is not this part's packets");
        let _gone = std::fs::remove_dir_all(folder);
    }
}
