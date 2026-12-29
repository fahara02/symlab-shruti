//! Streaming recognition for the live pass: words while the speaker is still speaking.
//!
//! The live pass is apart from the record path. A [`Streamer`] opens one [`LiveStream`] per open
//! part; sound is pushed to it as it comes, and its words are polled. Pushing never waits on the
//! network: the socket runs on a thread of its own behind a bounded queue, and when the stream
//! falls behind, sound is dropped from the live pass alone and counted. Nothing of the router
//! (the record path, which hears each finished part with a batch recogniser) waits on a stream.

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::HearFailure;

/// Words a stream heard.
///
/// A poll gives, in order, the words that became final since the last poll (never given again)
/// and then, after each update from the service, one provisional entry: the whole tail not final
/// yet, which replaces any provisional entry before it (empty when nothing is pending). The text
/// carries its own spacing: final texts joined end to end, then the provisional one, read as
/// the service wrote them. [`LiveText`] keeps that reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LiveWords {
    /// The words, with the spacing before them.
    pub text: String,
    /// Not final: the service may still change them.
    pub provisional: bool,
    /// Where they start in the stream's sound, when the service says.
    pub start_ms: Option<u64>,
    /// Where they end in the stream's sound, when the service says.
    pub end_ms: Option<u64>,
}

impl LiveWords {
    /// Final words, with no times.
    #[must_use]
    pub fn settled(text: &str) -> LiveWords {
        LiveWords {
            text: text.to_owned(),
            ..LiveWords::default()
        }
    }

    /// Provisional words, with no times.
    #[must_use]
    pub fn moving(text: &str) -> LiveWords {
        LiveWords {
            text: text.to_owned(),
            provisional: true,
            ..LiveWords::default()
        }
    }
}

/// The text a stream has given so far: the final words joined, and the provisional tail. Its two
/// halves are what `shruti_core::LiveWords` shows as `settled` and `moving`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveText {
    settled: String,
    moving: String,
}

impl LiveText {
    /// Takes in what a poll gave.
    pub fn take(&mut self, words: &[LiveWords]) {
        for word in words {
            if word.provisional {
                word.text.clone_into(&mut self.moving);
            } else {
                self.settled.push_str(&word.text);
            }
        }
    }

    /// The final words.
    #[must_use]
    pub fn settled(&self) -> &str {
        &self.settled
    }

    /// The words after them, which may still change.
    #[must_use]
    pub fn moving(&self) -> &str {
        &self.moving
    }
}

/// A streaming recognition service: it opens one live stream per part.
///
/// # Contract
///
/// - `open` never waits on the network: connecting happens on the stream's own thread, and a
///   failure to connect is the stream's failure, seen at its next push or poll;
/// - the language is forced, never guessed; `words` are sent as the service's key terms, cut
///   to its limits;
/// - no sound, word, text or key reaches a log, an error or a `Debug` form;
/// - `name` is fixed for the streamer's life and names the service, never a key or address.
pub trait Streamer: Send {
    /// Opens a stream hearing `language` at `sample_rate`, helped by the key terms `words`.
    ///
    /// # Errors
    ///
    /// `Refused` for a language, rate or setting the service does not take; `Unavailable` when
    /// no thread can be started.
    fn open(
        &mut self,
        language: &str,
        sample_rate: SampleRate,
        words: &[String],
    ) -> Result<Box<dyn LiveStream>, HearFailure>;

    /// The streamer's name.
    fn name(&self) -> &str;
}

/// One open stream: sound in, words out.
pub trait LiveStream: Send {
    /// Sends sound (16-bit mono samples at the stream's rate). It never waits more than a few
    /// milliseconds: when the stream is behind, the sound is dropped and counted.
    ///
    /// # Errors
    ///
    /// The stream's failure, once it failed; it takes no more sound then.
    fn push(&mut self, sound: &[i16]) -> Result<(), HearFailure>;

    /// The words heard since the last poll; it never waits.
    fn poll(&mut self) -> Vec<LiveWords>;

    /// Why the stream failed, if it did.
    fn failure(&mut self) -> Option<HearFailure>;

    /// Samples dropped because the stream was behind.
    fn dropped(&self) -> u64;

    /// Ends the sound and waits, at most `budget`, for the last words.
    ///
    /// # Errors
    ///
    /// `TimedOut` when the service did not finish within the budget; the stream's failure.
    fn finish(self: Box<Self>, budget: DurationMs) -> Result<Vec<LiveWords>, HearFailure>;
}

/// What a stream's handle sends its socket thread.
#[derive(Debug)]
pub(crate) enum Chunk {
    /// Sound.
    Sound(Vec<i16>),
    /// The sound is over: finish.
    Finish,
}

/// What a socket thread tells its stream's handle.
#[derive(Debug)]
pub(crate) enum Event {
    /// Words heard.
    Words(Vec<LiveWords>),
    /// The service gave its last words.
    Finished,
    /// The stream failed.
    Failed(HearFailure),
}

/// How long `finish` waits between tries to queue the end of the sound.
const FINISH_RETRY: Duration = Duration::from_millis(2);

/// The handle of a stream whose socket runs on its own thread.
#[derive(Debug)]
pub(crate) struct Piped {
    audio: SyncSender<Chunk>,
    events: Receiver<Event>,
    words: Vec<LiveWords>,
    failed: Option<HearFailure>,
    dropped: u64,
}

impl Piped {
    /// A handle over the two ends of its thread's channels.
    pub(crate) const fn new(audio: SyncSender<Chunk>, events: Receiver<Event>) -> Piped {
        Piped {
            audio,
            events,
            words: Vec::new(),
            failed: None,
            dropped: 0,
        }
    }

    /// Takes in what the thread said, without waiting.
    fn drain(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(event) => self.note(event),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let _first = self.failed.get_or_insert(HearFailure::Unavailable);
                    return;
                }
            }
        }
    }

    /// Takes in one event before the end.
    fn note(&mut self, event: Event) {
        match event {
            Event::Words(words) => self.words.extend(words),
            // A finish not asked for: the service ended the stream.
            Event::Finished => {
                let _first = self.failed.get_or_insert(HearFailure::Unavailable);
            }
            Event::Failed(why) => {
                let _first = self.failed.get_or_insert(why);
            }
        }
    }

    /// Queues the end of the sound, trying until `deadline`.
    fn queue_finish(&self, deadline: Instant) -> Result<(), HearFailure> {
        let mut chunk = Chunk::Finish;
        loop {
            match self.audio.try_send(chunk) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(HearFailure::Unavailable),
                Err(TrySendError::Full(back)) => chunk = back,
            }
            if Instant::now() >= deadline {
                return Err(HearFailure::TimedOut);
            }
            std::thread::sleep(FINISH_RETRY);
        }
    }

    /// Waits until `deadline` for the thread's last words.
    fn wait_finished(&mut self, deadline: Instant) -> Result<Vec<LiveWords>, HearFailure> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Words(words)) => self.words.extend(words),
                Ok(Event::Finished) => return Ok(std::mem::take(&mut self.words)),
                Ok(Event::Failed(why)) => return Err(why),
                Err(RecvTimeoutError::Timeout) => return Err(HearFailure::TimedOut),
                Err(RecvTimeoutError::Disconnected) => return Err(HearFailure::Unavailable),
            }
        }
    }
}

impl LiveStream for Piped {
    fn push(&mut self, sound: &[i16]) -> Result<(), HearFailure> {
        self.drain();
        if let Some(why) = self.failed {
            return Err(why);
        }
        if sound.is_empty() {
            return Ok(());
        }
        match self.audio.try_send(Chunk::Sound(sound.to_vec())) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                let samples = u64::try_from(sound.len()).unwrap_or(u64::MAX);
                self.dropped = self.dropped.saturating_add(samples);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => {
                self.failed = Some(HearFailure::Unavailable);
                Err(HearFailure::Unavailable)
            }
        }
    }

    fn poll(&mut self) -> Vec<LiveWords> {
        self.drain();
        std::mem::take(&mut self.words)
    }

    fn failure(&mut self) -> Option<HearFailure> {
        self.drain();
        self.failed
    }

    fn dropped(&self) -> u64 {
        self.dropped
    }

    fn finish(mut self: Box<Self>, budget: DurationMs) -> Result<Vec<LiveWords>, HearFailure> {
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(budget.0))
            .ok_or(HearFailure::Error)?;
        self.drain();
        if let Some(why) = self.failed {
            return Err(why);
        }
        self.queue_finish(deadline)?;
        self.wait_finished(deadline)
    }
}
