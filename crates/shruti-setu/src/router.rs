//! The router: one `Recognise` in front of several providers.
//!
//! For each clip it takes the providers named for the clip's language, in order, skips those
//! whose circuit is open (too many failures in a row, until a cool-down ends) or that are still
//! busy with an earlier clip, cuts the key terms to each provider's limit, and asks the first.
//! If the first has not answered after `hedge_after_ms`, it asks the next as well and takes the
//! first answer. A failed provider passes the clip to the next while the budget lasts. The
//! budget of the clip is never passed: every provider is given what is left of it.
//!
//! A provider that refuses its key (`Auth`) is set aside at once, for `auth_cool_down_ms`; one
//! whose quota is used up (`Quota`) for the time it asked (its `Retry-After`), or else for the
//! cool-down. The clip goes on to the next provider either way, and with a spend book the
//! provider is set aside for every router sharing it. When nobody is left to ask, the router
//! answers why: the part is never dropped.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use shruti_core::{DurationMs, TimeMs};
use shruti_hear::{
    Clock, Diarized, HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty,
};

use crate::provider::Provider;
use crate::spend::SpendBook;

mod settings;

use settings::note_health;
pub use settings::{
    AUTH_COOL_DOWN_DEFAULT_MS, BUDGET_MIN_MS, COOL_DOWN_DEFAULT_MS, Health, OPEN_AFTER_DEFAULT,
    QUOTA_WAIT_MAX_MS, RouterSettings,
};

/// One member's answer to a call: the member's place in the call's order, and what it heard,
/// with the speaker turns it gave (passed through as it gave them).
type MemberAnswer = (usize, Result<Diarized, HearFailure>);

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
    /// closed, not set aside, within the budget; and what the call answers if none of them
    /// does: the budget spent, or why a provider was set aside, or out of reach.
    fn candidates(&self, language: &str, now: TimeMs, sound_ms: u64) -> (Vec<usize>, HearFailure) {
        let (open, aside) = self.not_aside(self.hearing(language), now);
        let affordable: Vec<usize> = open
            .iter()
            .copied()
            .filter(|index| {
                self.slots
                    .get(*index)
                    .is_some_and(|slot| self.affordable(&slot.name, sound_ms))
            })
            .collect();
        let failure = if affordable.len() < open.len() {
            HearFailure::BudgetSpent
        } else {
            aside.unwrap_or(HearFailure::Unavailable)
        };
        (affordable, failure)
    }

    /// The slots named for `language` (or `*`) that hear it, in order.
    fn hearing(&self, language: &str) -> Vec<usize> {
        let names = self
            .settings
            .order
            .get(language)
            .or_else(|| self.settings.order.get("*"));
        let Some(names) = names else {
            return Vec::new();
        };
        names
            .iter()
            .filter_map(|name| self.slots.iter().position(|slot| &slot.name == name))
            .filter(|index| {
                self.slots.get(*index).is_some_and(|slot| {
                    slot.languages
                        .as_ref()
                        .is_none_or(|languages| languages.iter().any(|known| known == language))
                })
            })
            .collect()
    }

    /// Of `slots`, those not set aside at `now`; and why the first one set aside was.
    fn not_aside(&self, slots: Vec<usize>, now: TimeMs) -> (Vec<usize>, Option<HearFailure>) {
        let mut aside = None;
        let open = slots
            .into_iter()
            .filter(|index| {
                let why = self
                    .slots
                    .get(*index)
                    .and_then(|slot| self.set_aside(slot, now));
                if let Some(why) = why {
                    let _first = aside.get_or_insert(why);
                }
                why.is_none()
            })
            .collect();
        (open, aside)
    }

    /// Whether `slot` is not to be asked now, and why: its circuit open (with the reason it was
    /// set aside at once, if it was), or set aside in the shared book.
    fn set_aside(&self, slot: &Slot, now: TimeMs) -> Option<HearFailure> {
        if slot.health.open_until.is_some_and(|until| now < until) {
            return Some(slot.health.aside_for.unwrap_or(HearFailure::Unavailable));
        }
        self.spend
            .as_ref()
            .and_then(|(book, _tenant)| book.aside(&slot.name, wall_ms()))
    }

    /// Counts an answer or a failure of slot `index`. A key refused or a quota used up sets
    /// the provider aside at once, here and in the shared book.
    fn count(&mut self, index: usize, outcome: Result<(), HearFailure>) {
        let now = self.clock.now();
        let aside_ms = outcome.err().and_then(|why| self.aside_ms(why));
        let (open_after, cool_down) = (self.settings.open_after, self.settings.cool_down_ms);
        let Some(slot) = self.slots.get_mut(index) else {
            return;
        };
        note_health(
            &mut slot.health,
            outcome,
            (now, aside_ms),
            (open_after, cool_down),
        );
        let name = slot.name.clone();
        if let Some((book, _tenant)) = &self.spend {
            match (outcome, aside_ms) {
                (Err(why), Some(ms)) => book.set_aside(&name, why, wall_ms().saturating_add(ms)),
                (Ok(()), _) => book.take_back(&name),
                (Err(_), None) => {}
            }
        }
    }

    /// How long a failure sets its provider aside at once: a key refused for the auth
    /// cool-down, a quota used up for its `Retry-After` (at most an hour) or the cool-down.
    fn aside_ms(&self, why: HearFailure) -> Option<u64> {
        match why {
            HearFailure::Auth { .. } => Some(self.settings.auth_cool_down_ms),
            HearFailure::Quota { retry_after_s, .. } => Some(
                retry_after_s
                    .map_or(self.settings.cool_down_ms, |seconds| {
                        u64::from(seconds).saturating_mul(1_000)
                    })
                    .min(QUOTA_WAIT_MAX_MS),
            ),
            HearFailure::EmptyClip
            | HearFailure::Refused
            | HearFailure::Unavailable
            | HearFailure::TimedOut
            | HearFailure::Crashed
            | HearFailure::Broken
            | HearFailure::Error
            | HearFailure::BudgetSpent
            | HearFailure::Tls
            | HearFailure::Rejected { .. }
            | _ => None,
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
        let (mut queue, failure) = self.candidates(request.language, started, sound_ms(request));
        queue.reverse();
        let call = Call {
            request,
            key,
            deadline: started.0.saturating_add(request.budget.0),
            queue,
            running: Vec::new(),
            first: None,
            failure,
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
    /// Notes a provider's failure; a refusal of the clip, or the budget spent, is kept as the
    /// answer over other failures.
    fn failed(&mut self, index: usize, why: HearFailure) {
        self.running.retain(|running| *running != index);
        let kept = matches!(
            self.failure,
            HearFailure::Refused | HearFailure::Rejected { .. } | HearFailure::BudgetSpent
        );
        if !kept {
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
