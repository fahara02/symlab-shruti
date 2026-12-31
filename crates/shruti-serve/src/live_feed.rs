//! The live pass of a streaming recogniser (`streamers`): each dictation's open part is heard by
//! a `shruti_setu::LiveFeed` fed with its sound as it arrives, and the core reads its live words
//! from the feed's text, as it reads any live words.
//!
//! Nothing here waits: a push is queued or dropped, a poll takes what has come. A cut part's
//! stream is let go at once (its last words are not waited for: the record path hears the part),
//! and the next part opens a stream of its own. While the kill switch is on, or the dictation's
//! budget is spent, nothing is sent and no live words are read; the record path never passes
//! here. What the streams did (opened, failed, sound dropped) is counted in the metrics, and the
//! last failure since each count is counted and logged by its reason.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use shruti_core::{PartNo, SampleRate, Samples, Spoken};
use shruti_hear::{HearFailure, Listen, LiveSound};
use shruti_setu::{FeedStats, LiveFeed, LiveStream, LiveText, SpendBook, SpendLimits, Streamer};

use crate::metrics::Metrics;

/// A streamer shared by every dictation's live pass, with its budget.
pub struct LiveStreamer {
    streamer: Arc<Mutex<Box<dyn Streamer>>>,
    name: String,
    keyterms_max: usize,
    book: SpendBook,
}

impl LiveStreamer {
    /// A shared streamer held to `limits`, which meter it under its own name.
    #[must_use]
    pub fn new(streamer: Box<dyn Streamer>, limits: SpendLimits) -> LiveStreamer {
        LiveStreamer {
            name: streamer.name().to_owned(),
            streamer: Arc::new(Mutex::new(streamer)),
            keyterms_max: crate::streamers::STREAM_KEYTERMS_DEFAULT,
            book: SpendBook::new(limits),
        }
    }

    /// The same streamer, each stream sent at most `terms` key terms.
    #[must_use]
    pub fn with_keyterms_max(mut self, terms: usize) -> LiveStreamer {
        self.keyterms_max = terms;
        self
    }

    /// Its name: the service's.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What it spends, shared by every dictation.
    #[must_use]
    pub fn book(&self) -> &SpendBook {
        &self.book
    }

    /// The live pass of one dictation, spending for `tenant`.
    #[must_use]
    pub fn listen(&self, metrics: Arc<Metrics>, tenant: Option<&str>) -> FeedListen {
        FeedListen {
            streamer: SharedStreamer {
                streamer: Arc::clone(&self.streamer),
                name: self.name.clone(),
            },
            keyterms_max: self.keyterms_max,
            spending: (self.book.clone(), tenant.map(str::to_owned)),
            metrics,
            open: None,
            spent: false,
        }
    }
}

/// The shared streamer, as one feed's own. Opening a stream never waits on the network, so
/// the lock is held only a moment.
#[derive(Clone)]
struct SharedStreamer {
    streamer: Arc<Mutex<Box<dyn Streamer>>>,
    name: String,
}

impl Streamer for SharedStreamer {
    fn open(
        &mut self,
        language: &str,
        sample_rate: SampleRate,
        words: &[String],
    ) -> Result<Box<dyn LiveStream>, HearFailure> {
        let mut streamer = self.streamer.lock().unwrap_or_else(PoisonError::into_inner);
        streamer.open(language, sample_rate, words)
    }

    fn name(&self) -> &str {
        &self.name
    }
}

/// The stream of the open part.
struct Open {
    part: PartNo,
    rate: SampleRate,
    feed: LiveFeed,
    text: LiveText,
    /// The feed's statistics already counted in the metrics.
    counted: FeedStats,
}

/// One dictation's live pass over a shared streamer.
pub struct FeedListen {
    streamer: SharedStreamer,
    keyterms_max: usize,
    /// The shared book, and the tenant spending.
    spending: (SpendBook, Option<String>),
    metrics: Arc<Metrics>,
    open: Option<Open>,
    /// The budget is spent: nothing more is streamed for this dictation.
    spent: bool,
}

impl FeedListen {
    /// Lets the open part's stream go, its statistics counted.
    fn close(&mut self) {
        self.count();
        self.open = None;
    }

    /// Counts what the open stream did since the last count.
    fn count(&mut self) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let now = open.feed.stats();
        let before = open.counted;
        let dropped = now.dropped.saturating_sub(before.dropped);
        let dropped_ms = open.rate.duration_of(Samples(dropped)).0;
        self.metrics.live_streamed((
            now.opened.saturating_sub(before.opened),
            now.failures.saturating_sub(before.failures),
            dropped_ms,
        ));
        // The last failure since the last count, by its reason: a refused key or a quota used
        // up on the live pass is logged as on the record path.
        if now.failures > before.failures
            && let Some(failure) = now.last_failure
        {
            self.metrics.recogniser_failed(&self.streamer.name, failure);
        }
        open.counted = now;
    }

    /// Whether `ms` more of sound may be streamed now, spending it when it may.
    fn afford(&self, ms: u64) -> bool {
        let (book, tenant) = &self.spending;
        let at = (ms, wall_ms());
        let name = &self.streamer.name;
        let allowed = book.allows(name, tenant.as_deref(), at);
        if allowed {
            book.spend(name, tenant.as_deref(), at);
        }
        allowed
    }

    /// A stream for the part of `sound`.
    fn opening(&self, sound: &LiveSound<'_>) -> Open {
        let words: Vec<String> = sound
            .words
            .iter()
            .take(self.keyterms_max)
            .cloned()
            .collect();
        let streamer = Box::new(self.streamer.clone());
        Open {
            part: sound.part,
            rate: sound.sample_rate,
            feed: LiveFeed::new(streamer, sound.language, sound.sample_rate, &words),
            text: LiveText::default(),
            counted: FeedStats::default(),
        }
    }

    /// Why nothing is streamed now, if something stops it.
    fn stopped(&self) -> Option<HearFailure> {
        (self.metrics.live_stopped() || self.spent).then_some(HearFailure::BudgetSpent)
    }
}

impl Listen for FeedListen {
    fn sound(&mut self, sound: &LiveSound<'_>) {
        if self.stopped().is_some() {
            return self.close();
        }
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.part != sound.part)
        {
            self.close();
        }
        let samples = u64::try_from(sound.pcm.len()).unwrap_or(u64::MAX);
        if !self.afford(sound.sample_rate.duration_of(Samples(samples)).0) {
            self.spent = true;
            return self.close();
        }
        if self.open.is_none() {
            self.open = Some(self.opening(sound));
        }
        if let Some(open) = self.open.as_mut() {
            open.feed.push(sound.pcm);
        }
        self.count();
    }

    fn cut(&mut self, part: PartNo) {
        if self.open.as_ref().is_some_and(|open| open.part == part) {
            self.close();
        }
    }

    fn read(&mut self, part: PartNo) -> Result<Spoken, HearFailure> {
        if let Some(why) = self.stopped() {
            self.close();
            return Err(why);
        }
        let open = self.open.as_mut().filter(|open| open.part == part);
        let open = open.ok_or(HearFailure::Unavailable)?;
        let words = open.feed.poll();
        open.text.take(&words);
        let text = format!("{}{}", open.text.settled(), open.text.moving());
        self.count();
        Ok(Spoken::new(text))
    }
}

impl Drop for FeedListen {
    fn drop(&mut self) {
        self.close();
    }
}

/// Milliseconds since 1970 on the wall clock: the spend book's days are UTC days.
fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
