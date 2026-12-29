//! The live feed: one streamer kept open for the live pass, opened again after a failure.
//!
//! It is apart from the router on purpose: nothing of the record path holds it, waits on it or
//! is told of it. Its pushes and polls never wait on the network; a stream that failed is
//! opened again after a back-off that doubles up to a ceiling, and the sound pushed while no
//! stream is open is dropped from the live pass and counted.

use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::HearFailure;

use crate::stream::{LiveStream, LiveWords, Streamer};

/// The first wait before opening again after a failure, by default.
pub const BACKOFF_MIN_DEFAULT_MS: u64 = 250;
/// The longest wait before opening again, by default.
pub const BACKOFF_MAX_DEFAULT_MS: u64 = 10_000;

/// How the feed opens again after a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FeedSettings {
    /// The first wait after a failure.
    pub backoff_min_ms: u64,
    /// The longest wait; each failure in a row doubles the wait up to it.
    pub backoff_max_ms: u64,
}

impl Default for FeedSettings {
    fn default() -> FeedSettings {
        FeedSettings {
            backoff_min_ms: BACKOFF_MIN_DEFAULT_MS,
            backoff_max_ms: BACKOFF_MAX_DEFAULT_MS,
        }
    }
}

impl FeedSettings {
    /// Waits from `min_ms`, doubling up to `max_ms`.
    #[must_use]
    pub const fn backing_off(min_ms: u64, max_ms: u64) -> FeedSettings {
        FeedSettings {
            backoff_min_ms: min_ms,
            backoff_max_ms: max_ms,
        }
    }
}

/// What the feed has done so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FeedStats {
    /// Streams opened.
    pub opened: u64,
    /// Streams that failed, or could not be opened.
    pub failures: u64,
    /// The last failure.
    pub last_failure: Option<HearFailure>,
    /// Samples dropped from the live pass: a stream behind, or no stream open.
    pub dropped: u64,
    /// Whether a stream is open now.
    pub open: bool,
}

impl FeedStats {
    /// Streams opened again after the first.
    #[must_use]
    pub const fn reopened(&self) -> u64 {
        self.opened.saturating_sub(1)
    }
}

/// What a stream is opened with.
#[derive(Clone, Debug)]
struct Opening {
    language: String,
    sample_rate: SampleRate,
    words: Vec<String>,
}

/// One streamer kept open for the live pass of one part.
pub struct LiveFeed {
    streamer: Box<dyn Streamer>,
    opening: Opening,
    settings: FeedSettings,
    stream: Option<Box<dyn LiveStream>>,
    retry_at: Option<Instant>,
    backoff_ms: u64,
    stats: FeedStats,
    /// Words to give at the next poll: an empty provisional entry after a failure, so a tail
    /// shown from the lost stream is cleared.
    pending: Vec<LiveWords>,
}

impl std::fmt::Debug for LiveFeed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveFeed")
            .field("streamer", &self.streamer.name())
            .field("settings", &self.settings)
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

impl LiveFeed {
    /// A feed of `streamer` hearing `language` at `sample_rate` with the key terms `words`.
    /// The first stream opens at the first push or poll.
    #[must_use]
    pub fn new(
        streamer: Box<dyn Streamer>,
        language: &str,
        sample_rate: SampleRate,
        words: &[String],
    ) -> LiveFeed {
        let settings = FeedSettings::default();
        LiveFeed {
            streamer,
            opening: Opening {
                language: language.to_owned(),
                sample_rate,
                words: words.to_vec(),
            },
            backoff_ms: settings.backoff_min_ms,
            settings,
            stream: None,
            retry_at: None,
            stats: FeedStats::default(),
            pending: Vec::new(),
        }
    }

    /// The same feed, opening again after failures as `settings` say.
    #[must_use]
    pub const fn with_settings(mut self, settings: FeedSettings) -> LiveFeed {
        self.settings = settings;
        self.backoff_ms = settings.backoff_min_ms;
        self
    }

    /// Sends sound to the open stream; it never waits on the network and never fails. Sound
    /// pushed while no stream is open is dropped and counted.
    pub fn push(&mut self, sound: &[i16]) {
        self.ensure_open();
        let pushed = match self.stream.as_mut() {
            Some(stream) => stream.push(sound),
            None => Err(HearFailure::Unavailable),
        };
        if let Err(why) = pushed {
            if self.stream.is_some() {
                self.failed(why);
            }
            let samples = u64::try_from(sound.len()).unwrap_or(u64::MAX);
            self.stats.dropped = self.stats.dropped.saturating_add(samples);
        }
    }

    /// The words heard since the last poll; it never waits.
    pub fn poll(&mut self) -> Vec<LiveWords> {
        self.ensure_open();
        let mut words = std::mem::take(&mut self.pending);
        let Some(stream) = self.stream.as_mut() else {
            return words;
        };
        let heard = stream.poll();
        let failure = stream.failure();
        if !heard.is_empty() {
            self.backoff_ms = self.settings.backoff_min_ms;
        }
        words.extend(heard);
        if let Some(why) = failure {
            self.failed(why);
            words.append(&mut self.pending);
        }
        words
    }

    /// What the feed has done so far.
    #[must_use]
    pub fn stats(&self) -> FeedStats {
        let behind = self.stream.as_ref().map_or(0, |stream| stream.dropped());
        FeedStats {
            dropped: self.stats.dropped.saturating_add(behind),
            open: self.stream.is_some(),
            ..self.stats
        }
    }

    /// Ends the sound and waits, at most `budget`, for the open stream's last words.
    ///
    /// # Errors
    ///
    /// `Unavailable` when no stream is open; the stream's own failure or `TimedOut`.
    pub fn finish(mut self, budget: DurationMs) -> Result<Vec<LiveWords>, HearFailure> {
        let stream = self.stream.take().ok_or(HearFailure::Unavailable)?;
        stream.finish(budget)
    }

    /// Opens a stream when none is open and the back-off is over.
    fn ensure_open(&mut self) {
        if self.stream.is_some() || self.retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let opening = &self.opening;
        let opened = self
            .streamer
            .open(&opening.language, opening.sample_rate, &opening.words);
        match opened {
            Ok(stream) => {
                self.stream = Some(stream);
                self.retry_at = None;
                self.stats.opened = self.stats.opened.saturating_add(1);
            }
            Err(why) => self.failed(why),
        }
    }

    /// Notes a failure: the stream is let go and opened again after the back-off.
    fn failed(&mut self, why: HearFailure) {
        if let Some(stream) = self.stream.take() {
            self.stats.dropped = self.stats.dropped.saturating_add(stream.dropped());
            self.pending.push(LiveWords::moving(""));
        }
        self.stats.failures = self.stats.failures.saturating_add(1);
        self.stats.last_failure = Some(why);
        let wait = Duration::from_millis(self.backoff_ms);
        self.retry_at = Instant::now().checked_add(wait);
        self.backoff_ms = self
            .backoff_ms
            .saturating_mul(2)
            .min(self.settings.backoff_max_ms)
            .max(1);
    }
}
