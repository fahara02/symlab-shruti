//! The router: one `Recognise` in front of several providers.
//!
//! For each clip it takes the providers named for the clip's language, in order, skips those
//! whose circuit is open (too many failures in a row, until a cool-down ends) or that are still
//! busy with an earlier clip, cuts the key terms to each provider's limit, and asks the first.
//! If the first has not answered after `hedge_after_ms`, it asks the next as well and takes the
//! first answer. A failed provider passes the clip to the next while the budget lasts. The
//! budget of the clip is never passed: every provider is given what is left of it.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use shruti_core::{DurationMs, TimeMs};
use shruti_hear::{
    Clock, Diarized, HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty,
};

use crate::provider::Provider;
use crate::spend::SpendBook;

/// One member's answer to a call: the member's place in the call's order, and what it heard,
/// with the speaker turns it gave (passed through as it gave them).
type MemberAnswer = (usize, Result<Diarized, HearFailure>);

/// Failures in a row that open a provider's circuit, by default.
pub const OPEN_AFTER_DEFAULT: u32 = 3;
/// How long an open circuit stays open, by default.
pub const COOL_DOWN_DEFAULT_MS: u64 = 30_000;
/// The least budget worth giving a provider.
pub const BUDGET_MIN_MS: u64 = 200;

/// How the router chooses.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RouterSettings {
    /// Provider names by language code, in the order they are asked. `*` is any language not
    /// named.
    pub order: BTreeMap<String, Vec<String>>,
    /// Ask the next provider as well when the first has not answered by then; `None`: never.
    pub hedge_after_ms: Option<u64>,
    /// Failures in a row that open a circuit.
    pub open_after: u32,
    /// How long an open circuit stays open.
    pub cool_down_ms: u64,
}

impl RouterSettings {
    /// Every provider in this order for every language; no hedging.
    #[must_use]
    pub fn in_order(names: &[&str]) -> RouterSettings {
        let mut order = BTreeMap::new();
        let _old = order.insert(
            "*".to_owned(),
            names.iter().map(|name| (*name).to_owned()).collect(),
        );
        RouterSettings {
            order,
            hedge_after_ms: None,
            open_after: OPEN_AFTER_DEFAULT,
            cool_down_ms: COOL_DOWN_DEFAULT_MS,
        }
    }

    /// The same settings with these providers, in order, for `language` (`*`: any other).
    #[must_use]
    pub fn for_language(mut self, language: &str, names: &[&str]) -> RouterSettings {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        let _old = self.order.insert(language.to_owned(), names);
        self
    }

    /// The same settings, hedging a provider that has not answered after `ms`.
    #[must_use]
    pub const fn hedging_after(mut self, ms: u64) -> RouterSettings {
        self.hedge_after_ms = Some(ms);
        self
    }

    /// The same settings, opening a circuit after `failures` in a row for `cool_down_ms`.
    #[must_use]
    pub const fn opening_after(mut self, failures: u32, cool_down_ms: u64) -> RouterSettings {
        self.open_after = failures;
        self.cool_down_ms = cool_down_ms;
        self
    }
}

/// What the router knows of one provider's health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Health {
    /// Failures since its last answer.
    pub failures_in_row: u32,
    /// Its circuit is open until then.
    pub open_until: Option<TimeMs>,
    /// Answers given.
    pub answered: u64,
    /// Failures, all told.
    pub failed: u64,
    /// Times it was hedged against.
    pub hedged: u64,
}

/// Which provider answered a clip, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Answered {
    /// The provider's name.
    pub provider: String,
    /// Whether a hedge answered it.
    pub hedge: bool,
}

/// One provider as the router keeps it.
struct Slot {
    name: String,
    keyterms_max: usize,
    languages: Option<Vec<String>>,
    provider: Arc<Mutex<Box<dyn Provider>>>,
    health: Health,
}

/// Several providers behind one recogniser.
pub struct Router {
    slots: Vec<Slot>,
    settings: RouterSettings,
    clock: Box<dyn Clock + Send>,
    last: Option<Answered>,
    /// What is spent on metered providers, and the tenant this router spends for.
    spend: Option<(SpendBook, Option<String>)>,
}

impl std::fmt::Debug for Router {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.slots.iter().map(|slot| slot.name.as_str()).collect();
        formatter
            .debug_struct("Router")
            .field("providers", &names)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// Why a router could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouterError {
    /// Two providers share a name.
    SameName(String),
    /// The order names a provider that was not given.
    Unknown(String),
    /// No provider was given.
    Empty,
}

impl std::fmt::Display for RouterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RouterError::SameName(name) => write!(formatter, "two providers are named {name:?}"),
            RouterError::Unknown(name) => write!(formatter, "the order names {name:?}, not given"),
            RouterError::Empty => formatter.write_str("no provider"),
        }
    }
}

impl std::error::Error for RouterError {}

impl Router {
    /// A router over `providers`, choosing by `settings`.
    ///
    /// # Errors
    ///
    /// Two providers with one name, an order naming an unknown provider, or no provider.
    pub fn new(
        providers: Vec<Box<dyn Provider>>,
        settings: RouterSettings,
        clock: Box<dyn Clock + Send>,
    ) -> Result<Router, RouterError> {
        if providers.is_empty() {
            return Err(RouterError::Empty);
        }
        let mut slots: Vec<Slot> = Vec::with_capacity(providers.len());
        for provider in providers {
            let name = provider.name().to_owned();
            if slots.iter().any(|slot| slot.name == name) {
                return Err(RouterError::SameName(name));
            }
            slots.push(Slot {
                keyterms_max: provider.keyterms_max(),
                languages: provider.languages().map(<[String]>::to_vec),
                name,
                provider: Arc::new(Mutex::new(provider)),
                health: Health::default(),
            });
        }
        for name in settings.order.values().flatten() {
            if !slots.iter().any(|slot| &slot.name == name) {
                return Err(RouterError::Unknown(name.clone()));
            }
        }
        Ok(Router {
            slots,
            settings,
            clock,
            last: None,
            spend: None,
        })
    }

    /// The same router, keeping to the budgets of `book` and spending for `tenant`.
    #[must_use]
    pub fn spending(mut self, book: SpendBook, tenant: Option<&str>) -> Router {
        self.spend = Some((book, tenant.map(str::to_owned)));
        self
    }

    /// Whether the budget lets `sound_ms` go to the provider named `name`.
    fn affordable(&self, name: &str, sound_ms: u64) -> bool {
        self.spend.as_ref().is_none_or(|(book, tenant)| {
            book.allows(name, tenant.as_deref(), (sound_ms, wall_ms()))
        })
    }

    /// Notes `sound_ms` sent to the provider named `name`.
    fn spent(&self, name: &str, sound_ms: u64) {
        if let Some((book, tenant)) = &self.spend {
            book.spend(name, tenant.as_deref(), (sound_ms, wall_ms()));
        }
    }

    /// The health of the provider named `name`.
    #[must_use]
    pub fn health(&self, name: &str) -> Option<Health> {
        self.slots
            .iter()
            .find(|slot| slot.name == name)
            .map(|slot| slot.health)
    }

    /// Who answered the last clip that was heard.
    #[must_use]
    pub fn last_answered(&self) -> Option<&Answered> {
        self.last.as_ref()
    }

    /// The slots to ask for `language`, in order: named for it (or `*`), hearing it, circuit
    /// closed.
    fn candidates(&self, language: &str, now: TimeMs, sound_ms: u64) -> (Vec<usize>, bool) {
        let names = self
            .settings
            .order
            .get(language)
            .or_else(|| self.settings.order.get("*"));
        let Some(names) = names else {
            return (Vec::new(), false);
        };
        let open: Vec<usize> = names
            .iter()
            .filter_map(|name| self.slots.iter().position(|slot| &slot.name == name))
            .filter(|index| {
                self.slots.get(*index).is_some_and(|slot| {
                    let hears = slot
                        .languages
                        .as_ref()
                        .is_none_or(|languages| languages.iter().any(|known| known == language));
                    let closed = slot.health.open_until.is_none_or(|until| now >= until);
                    hears && closed
                })
            })
            .collect();
        let affordable: Vec<usize> = open
            .iter()
            .copied()
            .filter(|index| {
                self.slots
                    .get(*index)
                    .is_some_and(|slot| self.affordable(&slot.name, sound_ms))
            })
            .collect();
        let blocked = affordable.len() < open.len();
        (affordable, blocked)
    }

    /// Counts an answer or a failure of slot `index`.
    fn count(&mut self, index: usize, outcome: Result<(), HearFailure>) {
        let now = self.clock.now();
        let (open_after, cool_down) = (self.settings.open_after, self.settings.cool_down_ms);
        let Some(slot) = self.slots.get_mut(index) else {
            return;
        };
        match outcome {
            Ok(()) => {
                slot.health.failures_in_row = 0;
                slot.health.open_until = None;
                slot.health.answered = slot.health.answered.saturating_add(1);
            }
            // The clip's own fault says nothing of the provider's health.
            Err(HearFailure::EmptyClip | HearFailure::Refused) => {}
            Err(_) => {
                slot.health.failures_in_row = slot.health.failures_in_row.saturating_add(1);
                slot.health.failed = slot.health.failed.saturating_add(1);
                if slot.health.failures_in_row >= open_after {
                    slot.health.open_until = Some(TimeMs(now.0.saturating_add(cool_down)));
                }
            }
        }
    }

    /// Starts slot `index` on the call's clip in its own thread; the answer comes on the
    /// call's channel. False when the provider is still busy with an earlier clip.
    fn start(&self, index: usize, call: &Call<'_, '_>) -> bool {
        let Some(slot) = self.slots.get(index) else {
            return false;
        };
        let provider = Arc::clone(&slot.provider);
        if provider.try_lock().is_err() {
            return false;
        }
        let request = call.request;
        self.spent(&slot.name, sound_ms(request));
        let left = DurationMs(call.deadline.saturating_sub(self.clock.now().0));
        let sound = request.sound.to_vec();
        let language = request.language.to_owned();
        let words: Vec<String> = request
            .words
            .iter()
            .take(slot.keyterms_max)
            .cloned()
            .collect();
        let (sample_rate, part, key) = (request.sample_rate, request.part, call.key);
        let sender = call.sender.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("setu-{}", slot.name))
            .spawn(move || {
                let mut provider = provider.lock().unwrap_or_else(PoisonError::into_inner);
                let mut asked = Request::new(&sound, sample_rate, &language, left);
                asked.words = &words;
                asked.part = part;
                let heard = provider.hear_diarized(&asked, key);
                // Free before answering: the next clip must find the provider free once its
                // answer is known.
                drop(provider);
                let _gone = sender.send((index, heard));
            });
        spawned.is_ok()
    }

    /// Starts the next candidate of the call that is free; false when none is left.
    fn start_next(&self, call: &mut Call<'_, '_>) -> bool {
        while let Some(index) = call.queue.pop() {
            if self.start(index, call) {
                call.running.push(index);
                let _first = call.first.get_or_insert(index);
                return true;
            }
        }
        false
    }

    /// A call for this clip, with the channel its answers come on.
    fn call<'r, 'a>(
        &self,
        request: &'r Request<'a>,
        key: u64,
    ) -> (Call<'r, 'a>, mpsc::Receiver<MemberAnswer>) {
        let started = self.clock.now();
        let (sender, receiver) = mpsc::channel();
        let (mut queue, budget_blocked) =
            self.candidates(request.language, started, sound_ms(request));
        queue.reverse();
        let call = Call {
            request,
            key,
            deadline: started.0.saturating_add(request.budget.0),
            queue,
            running: Vec::new(),
            first: None,
            failure: if budget_blocked {
                HearFailure::BudgetSpent
            } else {
                HearFailure::Unavailable
            },
            hedged: false,
            sender,
        };
        (call, receiver)
    }

    /// Hears one clip through the providers.
    fn route(&mut self, request: &Request<'_>, key: u64) -> Result<Diarized, HearFailure> {
        refuse_empty(request)?;
        let (mut call, receiver) = self.call(request, key);
        loop {
            let left = call.deadline.saturating_sub(self.clock.now().0);
            if call.running.is_empty() {
                if left < BUDGET_MIN_MS {
                    return Err(call.out_of_time());
                }
                if !self.start_next(&mut call) {
                    return Err(call.failure);
                }
            }
            let wait = match self.settings.hedge_after_ms {
                Some(after) if !call.hedged && call.running.len() == 1 => after.min(left),
                _ => left,
            };
            match receiver.recv_timeout(Duration::from_millis(wait.max(1))) {
                Ok((index, Ok(heard))) => return Ok(self.answered(index, &call, heard)),
                Ok((index, Err(why))) => {
                    self.count(index, Err(why));
                    call.failed(index, why);
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.clock.now().0 >= call.deadline {
                        return Err(HearFailure::TimedOut);
                    }
                    self.hedge(&mut call);
                }
                Err(RecvTimeoutError::Disconnected) => return Err(HearFailure::Error),
            }
        }
    }

    /// Counts the answer of slot `index` and notes who gave it.
    fn answered(&mut self, index: usize, call: &Call<'_, '_>, heard: Diarized) -> Diarized {
        self.count(index, Ok(()));
        let hedge = Some(index) != call.first;
        let provider = self
            .slots
            .get(index)
            .map(|slot| slot.name.clone())
            .unwrap_or_default();
        self.last = Some(Answered { provider, hedge });
        heard
    }

    /// Asks the next provider as well, once per call, when hedging is on.
    fn hedge(&mut self, call: &mut Call<'_, '_>) {
        if call.hedged || call.running.len() != 1 || self.settings.hedge_after_ms.is_none() {
            return;
        }
        call.hedged = true;
        let slow = call.running.first().copied();
        if self.start_next(call)
            && let Some(slot) = slow.and_then(|slow| self.slots.get_mut(slow))
        {
            slot.health.hedged = slot.health.hedged.saturating_add(1);
        }
    }
}

/// One clip on its way through the providers.
struct Call<'r, 'a> {
    request: &'r Request<'a>,
    key: u64,
    deadline: u64,
    /// Candidates not asked yet, the next last.
    queue: Vec<usize>,
    running: Vec<usize>,
    first: Option<usize>,
    failure: HearFailure,
    hedged: bool,
    sender: mpsc::Sender<MemberAnswer>,
}

impl Call<'_, '_> {
    /// Notes a provider's failure; a refusal is kept as the answer over other failures.
    fn failed(&mut self, index: usize, why: HearFailure) {
        self.running.retain(|running| *running != index);
        if self.failure != HearFailure::Refused && self.failure != HearFailure::BudgetSpent {
            self.failure = why;
        }
    }

    /// What the call answers when the budget is spent with nobody running.
    fn out_of_time(&self) -> HearFailure {
        if self.first.is_some() {
            self.failure
        } else {
            HearFailure::TimedOut
        }
    }
}

impl Recognise for Router {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.route(request, 0).map(|heard| heard.timed.heard)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        self.route(request, request_key).map(|heard| heard.timed)
    }

    /// The answering member's speaker turns come with its words, as it gave them: its labels
    /// hold within this clip only.
    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<Diarized, HearFailure> {
        self.route(request, request_key)
    }
}

/// Milliseconds of sound in the request.
fn sound_ms(request: &Request<'_>) -> u64 {
    let samples = u64::try_from(request.sound.len()).unwrap_or(u64::MAX);
    samples
        .saturating_mul(1_000)
        .checked_div(u64::from(request.sample_rate.0))
        .unwrap_or(0)
}

/// Milliseconds since 1970 on the wall clock, for the budget's days.
fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
