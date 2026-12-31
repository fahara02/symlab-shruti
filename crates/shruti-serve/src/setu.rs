//! A `kind = "setu"` recogniser: Setu's router in front of other recognisers of the same file,
//! named by language in the order they are asked.
//!
//! ```toml
//! [recognisers.best]
//! kind = "setu"
//! order = { bn = ["scribe", "deepgram"], "*" = ["deepgram", "scribe"] }
//! hedge_ms = 2500
//! keyterms_max = { scribe = 100, deepgram = 100 }
//! daily_seconds = { scribe = 36000 }   # metered members; others (on-box) are never held back
//! tenant_daily_seconds = 7200          # per tenant, on metered members
//! skip_silent = true                   # no member is asked about a part with no speech-like sound
//! ```
//!
//! Hedging is off unless `hedge_ms` is set, and a hedge starts only after the first member has
//! been silent that long, never at once. Every router of the recogniser shares one spend book.
//!
//! A member whose key is refused (401, 403) is set aside at once for `auth_cool_down_seconds`
//! (600 by default), and one whose quota is used up (429, 402) for the time it asked, by every
//! dictation's router; the part goes to the next member. Each member's failures are counted
//! and logged under its own name ([`Watched`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;
use shruti_hear::{Diarized, HearFailure, Heard, HeardTimed, Recognise, Request};
use shruti_setu::{Named, Provider, Router, RouterSettings, SpendBook, SpendLimits};

use crate::metrics::Metrics;

use crate::worlds::{Maker, MakerPlan};

/// Key terms a member takes when its limit is not given.
const KEYTERMS_DEFAULT: usize = 100;

/// One `[recognisers.<name>]` of kind `setu`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetuSection {
    /// Member names by language code; `*` for any other language.
    order: BTreeMap<String, Vec<String>>,
    /// Ask the next member as well when the first has not answered after this long.
    hedge_ms: Option<u64>,
    /// Failures in a row that set a member aside.
    open_after: Option<u32>,
    /// How long a member stays aside.
    cool_down_seconds: Option<u64>,
    /// How long a member whose key was refused stays aside.
    auth_cool_down_seconds: Option<u64>,
    /// The most key terms each member takes.
    #[serde(default)]
    keyterms_max: BTreeMap<String, usize>,
    /// Seconds of sound a day each metered member may be sent.
    #[serde(default)]
    daily_seconds: BTreeMap<String, u64>,
    /// Seconds of sound a day one tenant may send to metered members.
    tenant_daily_seconds: Option<u64>,
    /// Whether it reads live words.
    #[serde(default)]
    pub live: bool,
    /// Whether a part without speech-like sound is answered empty without asking any member
    /// (no paid call for silence). Off unless set.
    #[serde(default)]
    pub skip_silent: bool,
}

/// The router and its members, not started.
#[derive(Clone, Debug)]
pub struct SetuPlan {
    /// The members, by name, with their key-term limits.
    pub members: Vec<(String, usize, MakerPlan)>,
    /// How the router chooses.
    pub settings: RouterSettings,
    /// What it may spend.
    pub limits: SpendLimits,
    /// Whether silence is answered without asking any member.
    pub skip_silent: bool,
}

/// The router and its members, started, with the spend book its routers share.
pub struct SetuMaker {
    /// The members, by name, with their key-term limits.
    pub members: Vec<(String, usize, Maker)>,
    /// How the router chooses.
    pub settings: RouterSettings,
    /// What is spent, shared by every dictation's router.
    pub book: SpendBook,
    /// Whether silence is answered without asking any member.
    pub skip_silent: bool,
}

/// Starts a plan: its members are started and its spend book is opened.
#[must_use]
pub fn start(plan: &SetuPlan) -> SetuMaker {
    let members = plan
        .members
        .iter()
        .map(|(name, keyterms, member)| (name.clone(), *keyterms, member.start()))
        .collect();
    SetuMaker {
        members,
        settings: plan.settings.clone(),
        book: SpendBook::new(plan.limits.clone()),
        skip_silent: plan.skip_silent,
    }
}

/// The plan of a `setu` section, its members taken from `plans` (recognisers of other kinds).
///
/// # Errors
///
/// A member that is not a recogniser of the file, or is itself a router; no `*` order.
pub fn plan(
    section: &SetuSection,
    plans: &BTreeMap<String, MakerPlan>,
) -> Result<SetuPlan, String> {
    let settings = settings_of(section)?;
    let mut members: Vec<(String, usize, MakerPlan)> = Vec::new();
    for name in settings.order.values().flatten() {
        if members.iter().any(|(known, _, _)| known == name) {
            continue;
        }
        let plan = plans
            .get(name)
            .ok_or_else(|| format!("order: {name:?} is not a recogniser"))?;
        if matches!(plan, MakerPlan::Setu(..)) {
            return Err(format!("order: {name:?} is a router itself"));
        }
        if matches!(plan, MakerPlan::Streamer(..)) {
            return Err(format!(
                "order: {name:?} is a streamer, for live words only"
            ));
        }
        let keyterms = section
            .keyterms_max
            .get(name)
            .copied()
            .unwrap_or(KEYTERMS_DEFAULT);
        members.push((name.clone(), keyterms, plan.clone()));
    }
    let limits = limits_of(section, &members)?;
    Ok(SetuPlan {
        members,
        settings,
        limits,
        skip_silent: section.skip_silent,
    })
}

/// How the router of a section chooses.
fn settings_of(section: &SetuSection) -> Result<RouterSettings, String> {
    let mut settings = RouterSettings::in_order(&[]);
    settings.order.clear();
    for (language, names) in &section.order {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        settings = settings.for_language(language, &names);
    }
    if !settings.order.contains_key("*") {
        return Err("order: needs \"*\", the members for any other language".to_owned());
    }
    if let Some(ms) = section.hedge_ms {
        settings = settings.hedging_after(ms);
    }
    let failures = section.open_after.unwrap_or(settings.open_after);
    let cool_down = section
        .cool_down_seconds
        .map_or(settings.cool_down_ms, |seconds| {
            seconds.saturating_mul(1_000)
        });
    settings = settings.opening_after(failures, cool_down);
    if let Some(seconds) = section.auth_cool_down_seconds {
        settings = settings.setting_aside_on_auth(seconds.saturating_mul(1_000));
    }
    Ok(settings)
}

/// The spend limits of a section; every metered name must be a member.
fn limits_of(
    section: &SetuSection,
    members: &[(String, usize, MakerPlan)],
) -> Result<SpendLimits, String> {
    let mut limits = SpendLimits::default();
    for (name, seconds) in &section.daily_seconds {
        if !members.iter().any(|(known, _, _)| known == name) {
            return Err(format!("daily_seconds: {name:?} is not a member"));
        }
        limits = limits.provider(name, *seconds);
    }
    if let Some(seconds) = section.tenant_daily_seconds {
        limits = limits.per_tenant(seconds);
    }
    Ok(limits)
}

/// A router for one dictation over its members' recognisers (each made by `make_member`),
/// spending for `tenant`.
pub fn make(
    router: &SetuMaker,
    tenant: Option<&str>,
    make_member: &dyn Fn(&Maker) -> Box<dyn Recognise + Send>,
) -> Option<Box<dyn Recognise + Send>> {
    make_named(router, tenant, &|_name, maker| make_member(maker))
}

/// As [`make`], `make_member` given each member's name as well.
pub fn make_named(
    router: &SetuMaker,
    tenant: Option<&str>,
    make_member: &dyn Fn(&str, &Maker) -> Box<dyn Recognise + Send>,
) -> Option<Box<dyn Recognise + Send>> {
    let providers: Vec<Box<dyn Provider>> = router
        .members
        .iter()
        .map(|(name, keyterms, maker)| -> Box<dyn Provider> {
            Box::new(Named::new(name, *keyterms, make_member(name, maker)))
        })
        .collect();
    let clock = Box::new(shruti_hear::SystemClock::new());
    let made = Router::new(providers, router.settings.clone(), clock).ok()?;
    Some(Box::new(made.spending(router.book.clone(), tenant)))
}

/// A router's member whose every failure is counted and logged under the member's name
/// ([`Metrics::recogniser_failed`]), so a refused key of one member is seen even when the next
/// member answers.
pub struct Watched {
    name: String,
    inner: Box<dyn Recognise + Send>,
    metrics: Arc<Metrics>,
}

impl Watched {
    /// `inner`, known as `name`, its failures noted in `metrics`.
    #[must_use]
    pub fn new(name: &str, inner: Box<dyn Recognise + Send>, metrics: Arc<Metrics>) -> Watched {
        Watched {
            name: name.to_owned(),
            inner,
            metrics,
        }
    }

    /// Notes the failure of an answer, if it is one.
    fn note<T>(&self, heard: Result<T, HearFailure>) -> Result<T, HearFailure> {
        if let Err(failure) = &heard {
            self.metrics.recogniser_failed(&self.name, *failure);
        }
        heard
    }
}

impl Recognise for Watched {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        let heard = self.inner.hear(request);
        self.note(heard)
    }

    fn hear_keyed(&mut self, request: &Request<'_>, key: u64) -> Result<HeardTimed, HearFailure> {
        let heard = self.inner.hear_keyed(request, key);
        self.note(heard)
    }

    /// The member's speaker turns pass through with its words.
    fn hear_diarized(&mut self, request: &Request<'_>, key: u64) -> Result<Diarized, HearFailure> {
        let heard = self.inner.hear_diarized(request, key);
        self.note(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recogniser that answers "one two" with two speaker turns, or fails as told.
    struct Turns(Option<HearFailure>);

    impl Recognise for Turns {
        fn hear(&mut self, _request: &Request<'_>) -> Result<Heard, HearFailure> {
            self.0.map_or_else(
                || {
                    Ok(Heard {
                        text: shruti_core::Spoken::new("one two".to_owned()),
                        confidence: None,
                    })
                },
                Err,
            )
        }

        fn hear_diarized(
            &mut self,
            request: &Request<'_>,
            key: u64,
        ) -> Result<Diarized, HearFailure> {
            let timed = self.hear_keyed(request, key)?;
            let turns = vec![
                shruti_hear::SpeakerTurn::new((0, 0), "spk_0", None).unwrap(),
                shruti_hear::SpeakerTurn::new((1, 1), "spk_1", None).unwrap(),
            ];
            Ok(Diarized::new(timed).with_turns(turns))
        }
    }

    // covers: REQ-FAIL-005
    #[test]
    fn a_watched_member_passes_its_turns_and_counts_its_failures() {
        let metrics = Arc::new(Metrics::new());
        let sound = [300_i16; 1_600];
        let request = Request::new(
            &sound,
            shruti_core::SampleRate(16_000),
            "en",
            shruti_core::DurationMs(1_000),
        );
        let mut good = Watched::new("good", Box::new(Turns(None)), Arc::clone(&metrics));
        assert_eq!(good.hear_diarized(&request, 1).unwrap().turns.len(), 2);
        let auth = HearFailure::Auth { status: Some(403) };
        let mut bad = Watched::new("bad", Box::new(Turns(Some(auth))), Arc::clone(&metrics));
        assert_eq!(bad.hear_diarized(&request, 1).err(), Some(auth));
        let series = "shruti_recogniser_failures_total{recogniser=\"bad\",\
                      why=\"auth\",status=\"403\"}";
        assert_eq!(metrics.snapshot(None).get(series), 1);
    }
}
