//! The router's choices: order by language, failing over, the circuit, hedging, key-term
//! limits and the budget.
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    missing_docs,
    unused_results
)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate, Spoken};
use shruti_hear::{HearFailure, Heard, Recognise, Request, SystemClock};
use shruti_setu::{Provider, Router, RouterSettings};

/// A provider that waits, then answers its own name or fails; it notes what it was given.
struct Fake {
    name: &'static str,
    waits: Duration,
    fails: Option<HearFailure>,
    keyterms_max: usize,
    languages: Option<Vec<String>>,
    seen: Arc<Mutex<Vec<(usize, u64)>>>,
}

impl Fake {
    fn new(name: &'static str) -> Fake {
        Fake {
            name,
            waits: Duration::ZERO,
            fails: None,
            keyterms_max: 100,
            languages: None,
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }
    fn waiting(mut self, ms: u64) -> Fake {
        self.waits = Duration::from_millis(ms);
        self
    }
    fn failing(mut self, why: HearFailure) -> Fake {
        self.fails = Some(why);
        self
    }
}

impl Recognise for Fake {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.seen
            .lock()
            .unwrap()
            .push((request.words.len(), request.budget.0));
        std::thread::sleep(self.waits.min(Duration::from_millis(request.budget.0)));
        if let Some(why) = self.fails {
            return Err(why);
        }
        Ok(Heard {
            text: Spoken::new(self.name.to_owned()),
            confidence: None,
        })
    }
}

impl Provider for Fake {
    fn name(&self) -> &str {
        self.name
    }
    fn keyterms_max(&self) -> usize {
        self.keyterms_max
    }
    fn languages(&self) -> Option<&[String]> {
        self.languages.as_deref()
    }
}

const SOUND: [i16; 1600] = [100; 1600];

fn router(providers: Vec<Fake>, settings: RouterSettings) -> Router {
    let boxed = providers
        .into_iter()
        .map(|fake| Box::new(fake) as Box<dyn Provider>)
        .collect();
    Router::new(boxed, settings, Box::new(SystemClock::new())).unwrap()
}

fn hear(
    router: &mut Router,
    language: &str,
    budget: u64,
    words: &[String],
) -> Result<String, HearFailure> {
    let mut request = Request::new(&SOUND, SampleRate(16_000), language, DurationMs(budget));
    request.words = words;
    router
        .hear(&request)
        .map(|heard| heard.text.as_str().to_owned())
}

// covers: REQ-SETU-001
#[test]
fn the_first_provider_named_for_the_language_answers_and_any_other_language_takes_the_star() {
    let settings = RouterSettings::in_order(&["a"]).for_language("bn", &["b", "a"]);
    let mut router = router(vec![Fake::new("a"), Fake::new("b")], settings);
    assert_eq!(hear(&mut router, "bn", 2_000, &[]).unwrap(), "b");
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "a");
}

// covers: REQ-SETU-002
#[test]
fn a_failure_passes_the_clip_to_the_next_and_a_refusal_is_not_held_against_the_provider() {
    let mut router = router(
        vec![
            Fake::new("a").failing(HearFailure::Unavailable),
            Fake::new("b"),
        ],
        RouterSettings::in_order(&["a", "b"]),
    );
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "b");
    assert_eq!(router.health("a").unwrap().failures_in_row, 1);
    assert_eq!(router.last_answered().unwrap().provider, "b");
    let mut refusing = Router::new(
        vec![Box::new(Fake::new("r").failing(HearFailure::Refused))],
        RouterSettings::in_order(&["r"]),
        Box::new(SystemClock::new()),
    )
    .unwrap();
    assert_eq!(
        hear(&mut refusing, "en", 2_000, &[]),
        Err(HearFailure::Refused)
    );
    assert_eq!(refusing.health("r").unwrap().failures_in_row, 0);
}

// covers: REQ-SETU-003
#[test]
fn failures_in_a_row_open_the_circuit_and_an_open_provider_is_not_asked() {
    let a = Fake::new("a").failing(HearFailure::Crashed);
    let seen = Arc::clone(&a.seen);
    let settings = RouterSettings::in_order(&["a", "b"]).opening_after(2, 30_000);
    let mut router = router(vec![a, Fake::new("b")], settings);
    for _ in 0..2 {
        assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "b");
    }
    assert!(router.health("a").unwrap().open_until.is_some());
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "b");
    assert_eq!(seen.lock().unwrap().len(), 2, "not asked while open");
}

// covers: REQ-SETU-004
#[test]
fn a_slow_first_provider_is_hedged_and_the_first_answer_wins() {
    let settings = RouterSettings::in_order(&["slow", "fast"]).hedging_after(100);
    let mut router = router(
        vec![Fake::new("slow").waiting(1_500), Fake::new("fast")],
        settings,
    );
    let started = Instant::now();
    assert_eq!(hear(&mut router, "en", 3_000, &[]).unwrap(), "fast");
    assert!(
        started.elapsed() < Duration::from_millis(1_000),
        "{:?}",
        started.elapsed()
    );
    assert!(router.last_answered().unwrap().hedge);
    assert_eq!(router.health("slow").unwrap().hedged, 1);
}

// covers: REQ-SETU-005
#[test]
fn key_terms_are_cut_to_each_provider_limit_and_the_budget_is_never_passed() {
    let mut small = Fake::new("small");
    small.keyterms_max = 2;
    let seen = Arc::clone(&small.seen);
    let mut router = router(vec![small], RouterSettings::in_order(&["small"]));
    let words: Vec<String> = (0..5).map(|n| format!("term{n}")).collect();
    hear(&mut router, "en", 2_000, &words).unwrap();
    let (count, budget) = seen.lock().unwrap()[0];
    assert_eq!(count, 2);
    assert!(budget <= 2_000);
    let mut slow = router_of_slow();
    let started = Instant::now();
    assert_eq!(hear(&mut slow, "en", 500, &[]), Err(HearFailure::TimedOut));
    assert!(
        started.elapsed() < Duration::from_millis(800),
        "{:?}",
        started.elapsed()
    );
}

fn router_of_slow() -> Router {
    struct Stuck;
    impl Recognise for Stuck {
        fn hear(&mut self, _request: &Request<'_>) -> Result<Heard, HearFailure> {
            std::thread::sleep(Duration::from_millis(3_000));
            Err(HearFailure::TimedOut)
        }
    }
    impl Provider for Stuck {
        fn name(&self) -> &str {
            "stuck"
        }
    }
    Router::new(
        vec![Box::new(Stuck)],
        RouterSettings::in_order(&["stuck"]),
        Box::new(SystemClock::new()),
    )
    .unwrap()
}

// covers: REQ-SETU-006
#[test]
fn a_provider_that_does_not_hear_the_language_is_never_asked_and_bad_settings_are_refused() {
    let mut only_bn = Fake::new("bn-only");
    only_bn.languages = Some(vec!["bn".to_owned()]);
    let mut router = router(
        vec![only_bn, Fake::new("any")],
        RouterSettings::in_order(&["bn-only", "any"]),
    );
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "any");
    assert_eq!(hear(&mut router, "bn", 2_000, &[]).unwrap(), "bn-only");
    let unknown = Router::new(
        vec![Box::new(Fake::new("a"))],
        RouterSettings::in_order(&["a", "ghost"]),
        Box::new(SystemClock::new()),
    );
    assert!(unknown.is_err());
    let twice = Router::new(
        vec![Box::new(Fake::new("a")), Box::new(Fake::new("a"))],
        RouterSettings::in_order(&["a"]),
        Box::new(SystemClock::new()),
    );
    assert!(twice.is_err());
}

// covers: REQ-SETU-007
#[test]
fn a_spent_provider_is_passed_over_for_an_unmetered_one_and_nothing_left_is_budget_spent() {
    use shruti_setu::{SpendBook, SpendLimits};
    // Each clip is 100 ms; the cloud provider may have 1 second a day.
    let book = SpendBook::new(SpendLimits::default().provider("cloud", 1));
    let mut router = router(
        vec![Fake::new("cloud"), Fake::new("box")],
        RouterSettings::in_order(&["cloud", "box"]),
    )
    .spending(book.clone(), None);
    for _ in 0..10 {
        assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "cloud");
    }
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "box");
    assert_eq!(book.sent_ms().get("cloud"), Some(&1_000));
    assert_eq!(book.sent_ms().get("box"), Some(&100));
    // Another router on the same book sees what was spent.
    let mut only_cloud = router_over(vec![Fake::new("cloud")], &["cloud"]).spending(book, None);
    assert_eq!(
        hear(&mut only_cloud, "en", 2_000, &[]),
        Err(HearFailure::BudgetSpent)
    );
}

// covers: REQ-SETU-007
#[test]
fn a_tenant_day_is_held_on_metered_providers_only_and_days_begin_again() {
    use shruti_setu::{SpendBook, SpendLimits};
    let book = SpendBook::new(SpendLimits::default().provider("cloud", 100).per_tenant(1));
    let mut first = router_over(
        vec![Fake::new("cloud"), Fake::new("box")],
        &["cloud", "box"],
    )
    .spending(book.clone(), Some("t-1"));
    for _ in 0..10 {
        assert_eq!(hear(&mut first, "en", 2_000, &[]).unwrap(), "cloud");
    }
    assert_eq!(hear(&mut first, "en", 2_000, &[]).unwrap(), "box");
    let mut second =
        router_over(vec![Fake::new("cloud")], &["cloud"]).spending(book.clone(), Some("t-2"));
    assert_eq!(hear(&mut second, "en", 2_000, &[]).unwrap(), "cloud");
    // The book's days: what was spent on one day leaves the next untouched.
    let day = 86_400_000;
    let fresh = SpendBook::new(SpendLimits::default().provider("cloud", 1));
    fresh.spend("cloud", None, (1_000, 5 * day + 10));
    assert!(!fresh.allows("cloud", None, (1, 5 * day + 20)));
    assert!(fresh.allows("cloud", None, (1_000, 6 * day)));
}

fn router_over(providers: Vec<Fake>, names: &[&str]) -> Router {
    router(providers, RouterSettings::in_order(names))
}

// covers: REQ-FAIL-004
#[test]
fn a_refused_key_sets_the_member_aside_and_the_clip_goes_to_the_next() {
    use shruti_setu::{SpendBook, SpendLimits};
    let auth = HearFailure::Auth { status: Some(401) };
    let a = Fake::new("a").failing(auth);
    let asked = Arc::clone(&a.seen);
    let book = SpendBook::new(SpendLimits::default());
    let settings = RouterSettings::in_order(&["a", "b"]).setting_aside_on_auth(60_000);
    let mut first = router(vec![a, Fake::new("b")], settings).spending(book.clone(), None);
    assert_eq!(hear(&mut first, "en", 2_000, &[]).unwrap(), "b");
    let health = first.health("a").unwrap();
    assert_eq!(health.aside_for, Some(auth), "A is marked with the reason");
    assert!(health.open_until.is_some(), "after one refusal, not three");
    // A is not asked again: not by this router, nor by another dictation's on the same book.
    assert_eq!(hear(&mut first, "en", 2_000, &[]).unwrap(), "b");
    let a_again = Fake::new("a");
    let asked_again = Arc::clone(&a_again.seen);
    let mut second = router_over(vec![a_again, Fake::new("b")], &["a", "b"]).spending(book, None);
    assert_eq!(hear(&mut second, "en", 2_000, &[]).unwrap(), "b");
    assert_eq!(
        asked.lock().unwrap().len(),
        1,
        "the refused key is tried once"
    );
    assert!(asked_again.lock().unwrap().is_empty());
    // With nobody else to ask, the clip is answered with the reason, never dropped silently.
    let mut alone = router_over(vec![Fake::new("a").failing(auth)], &["a"]);
    assert_eq!(hear(&mut alone, "en", 2_000, &[]), Err(auth));
    assert_eq!(hear(&mut alone, "en", 2_000, &[]), Err(auth));
}

// covers: REQ-FAIL-004
#[test]
fn a_quota_used_up_sets_the_member_aside_for_the_wait_it_asked() {
    use shruti_setu::{SpendBook, SpendLimits};
    let quota = HearFailure::Quota {
        status: Some(429),
        retry_after_s: Some(1),
    };
    let book = SpendBook::new(SpendLimits::default());
    let mut router = router(
        vec![Fake::new("a").failing(quota), Fake::new("b")],
        RouterSettings::in_order(&["a", "b"]),
    )
    .spending(book.clone(), None);
    assert_eq!(hear(&mut router, "en", 2_000, &[]).unwrap(), "b");
    assert_eq!(router.health("a").unwrap().aside_for, Some(quota));
    assert_eq!(book.aside("a", wall_ms()), Some(quota));
    assert_eq!(book.aside("a", wall_ms() + 1_500), None, "the wait is over");
    // A request the provider rejects (400) is the clip's fault: the member is not set aside.
    let rejected = HearFailure::Rejected { status: 400 };
    let mut rejecting = router_over(vec![Fake::new("r").failing(rejected)], &["r"]);
    assert_eq!(hear(&mut rejecting, "en", 2_000, &[]), Err(rejected));
    assert_eq!(rejecting.health("r").unwrap().failures_in_row, 0);
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A provider that answers "one two" and says who spoke each word.
struct Diarizing;

impl Recognise for Diarizing {
    fn hear(&mut self, _request: &Request<'_>) -> Result<Heard, HearFailure> {
        Ok(Heard {
            text: Spoken::new("one two".to_owned()),
            confidence: None,
        })
    }

    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        key: u64,
    ) -> Result<shruti_hear::Diarized, HearFailure> {
        let timed = self.hear_keyed(request, key)?;
        let turns = vec![
            shruti_hear::SpeakerTurn::new((0, 0), "spk_0", None).unwrap(),
            shruti_hear::SpeakerTurn::new((1, 1), "spk_1", None).unwrap(),
        ];
        Ok(shruti_hear::Diarized::new(timed).with_turns(turns))
    }
}

impl Provider for Diarizing {
    fn name(&self) -> &str {
        "d"
    }
}

// covers: REQ-SPEAKERS-004
#[test]
fn the_answering_members_speaker_turns_pass_through_the_router_and_its_name() {
    let named = shruti_setu::Named::new("named", 100, Box::new(Diarizing));
    let mut router = Router::new(
        vec![
            Box::new(Fake::new("a").failing(HearFailure::Unavailable)),
            Box::new(named),
        ],
        RouterSettings::in_order(&["a", "named"]),
        Box::new(SystemClock::new()),
    )
    .unwrap();
    let request = Request::new(&SOUND, SampleRate(16_000), "en", DurationMs(2_000));
    let heard = router.hear_diarized(&request, 3).unwrap();
    assert_eq!(heard.timed.heard.text.as_str(), "one two");
    let labels: Vec<&str> = heard.turns.iter().map(|turn| turn.label.as_str()).collect();
    assert_eq!(labels, ["spk_0", "spk_1"]);
    assert_eq!(router.last_answered().unwrap().provider, "named");
}
