//! The hub's side of the decoder sidecar: it starts the sidecar on first use, sends each part,
//! keeps the deadline, and replaces a sidecar that crashes, hangs or breaks the protocol, within
//! a restart budget and with a growing pause between failed starts, so a sidecar that dies at
//! once on every start does not take the hub with it. Parts are decoded one at a time.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::process::{Process, Received, SidecarCommand};
use crate::wire::{READY_BYTES_MAX, Reply, Request, Unfit, ready_decoder};

/// How the sidecar is supervised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecoderSettings {
    /// How to start it.
    pub command: SidecarCommand,
    /// Time one part's decode may take.
    pub decode_budget: Duration,
    /// Time a sidecar has from its start to ready.
    pub start_budget: Duration,
    /// Starts allowed within one window, the first included; crashes use them up, timeouts not.
    pub starts_max: u32,
    /// The window the starts are counted in.
    pub start_window: Duration,
    /// The first pause after a failed start; it doubles with each failure, up to `pause_max`.
    pub pause_min: Duration,
    /// The longest pause between failed starts.
    pub pause_max: Duration,
    /// The decoder the sidecar must name when ready (such as `libopus 1.6.1`); another is
    /// refused, so the digest of decoded sound always comes from the pinned decoder.
    pub pinned: Option<String>,
}

impl DecoderSettings {
    /// Settings for this sidecar: 5 s per part, 10 s to start, 5 starts a minute, pauses from
    /// 100 ms to 5 s, no pin.
    #[must_use]
    pub fn new(command: SidecarCommand) -> DecoderSettings {
        DecoderSettings {
            command,
            decode_budget: Duration::from_secs(5),
            start_budget: Duration::from_secs(10),
            starts_max: 5,
            start_window: Duration::from_secs(60),
            pause_min: Duration::from_millis(100),
            pause_max: Duration::from_secs(5),
            pinned: None,
        }
    }
}

/// Why a part was not decoded. The names say where it went wrong, never what was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// No sidecar: it could not start, named another decoder, or rests after too many crashes.
    Unavailable,
    /// The part breaks a bound of the protocol; nothing was sent.
    Unfit(Unfit),
    /// The sidecar refused it: a bad packet, or less sound than the part's length.
    Refused,
    /// The sidecar did not answer in time; it was replaced.
    TimedOut,
    /// The sidecar died; it is replaced at the next part.
    Crashed,
    /// The sidecar answered something else; it was replaced.
    Broken,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            DecodeError::Unavailable => "decoder unavailable",
            DecodeError::Unfit(_) => "part out of bounds",
            DecodeError::Refused => "decoder refused the part",
            DecodeError::TimedOut => "decoder timed out",
            DecodeError::Crashed => "decoder crashed",
            DecodeError::Broken => "decoder broke the protocol",
        })
    }
}

impl std::error::Error for DecodeError {}

/// A part to decode: its packets, the pre-skip and its length, both in 16 kHz samples.
#[derive(Clone, Copy, Debug)]
pub struct Part<'a> {
    /// Samples to drop at the start.
    pub pre_skip: u32,
    /// The part's samples.
    pub samples: u32,
    /// The packets, in order.
    pub packets: &'a [Vec<u8>],
}

/// Something that decodes a part: the supervised sidecar, or a fake in tests.
pub trait Decode: Send + Sync {
    /// Exactly `part.samples` samples from the pre-skip on.
    ///
    /// # Errors
    ///
    /// Why the part was not decoded.
    fn decode(&self, part: Part<'_>) -> Result<Vec<i16>, DecodeError>;
}

/// What happened to the sidecar so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecoderCounts {
    /// Sidecars started and ready.
    pub starts: u64,
    /// Parts decoded.
    pub decoded: u64,
    /// Parts refused by the sidecar.
    pub refused: u64,
    /// Sidecars that died or broke the protocol.
    pub crashes: u64,
    /// Sidecars replaced because a part took too long.
    pub timeouts: u64,
    /// Parts answered unavailable.
    pub unavailable: u64,
}

/// The supervised sidecar.
pub struct Decoder {
    settings: DecoderSettings,
    state: Mutex<State>,
}

/// The sidecar now, and its history.
struct State {
    running: Option<Process>,
    name: Option<String>,
    starts: VecDeque<Instant>,
    failures: u32,
    resting_until: Option<Instant>,
    next_id: u32,
    counts: DecoderCounts,
}

impl Decoder {
    /// A decoder whose sidecar starts at the first part.
    #[must_use]
    pub fn new(settings: DecoderSettings) -> Decoder {
        Decoder {
            settings,
            state: Mutex::new(State {
                running: None,
                name: None,
                starts: VecDeque::new(),
                failures: 0,
                resting_until: None,
                next_id: 0,
                counts: DecoderCounts::default(),
            }),
        }
    }

    /// What happened so far.
    #[must_use]
    pub fn counts(&self) -> DecoderCounts {
        self.lock().counts
    }

    /// The decoder the last ready sidecar named.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        self.lock().name.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The running sidecar, started now if there is none and the budget allows.
    fn ensure(&self, state: &mut State) -> Result<(), DecodeError> {
        if state.running.is_some() {
            return Ok(());
        }
        let now = Instant::now();
        if state.resting_until.is_some_and(|until| now < until) || !self.allow_start(state, now) {
            return Err(DecodeError::Unavailable);
        }
        match self.start() {
            Ok((process, name)) => {
                state.running = Some(process);
                state.name = Some(name);
                state.counts.starts = state.counts.starts.saturating_add(1);
                Ok(())
            }
            Err(error) => {
                self.rest(state, now);
                Err(error)
            }
        }
    }

    /// True, and counted, when a start at `now` is within the budget.
    fn allow_start(&self, state: &mut State, now: Instant) -> bool {
        while let Some(oldest) = state.starts.front() {
            if now.saturating_duration_since(*oldest) < self.settings.start_window {
                break;
            }
            let _gone = state.starts.pop_front();
        }
        let within =
            u32::try_from(state.starts.len()).is_ok_and(|count| count < self.settings.starts_max);
        if within {
            state.starts.push_back(now);
        }
        within
    }

    /// After a failed start or a crash: the next start waits, longer each time in a row.
    fn rest(&self, state: &mut State, now: Instant) {
        let doublings = state.failures.min(16);
        let pause = self
            .settings
            .pause_min
            .checked_mul(1_u32.wrapping_shl(doublings))
            .unwrap_or(self.settings.pause_max)
            .min(self.settings.pause_max);
        state.failures = state.failures.saturating_add(1);
        state.resting_until = now.checked_add(pause);
    }

    /// Starts a sidecar and waits for it to say ready, naming the pinned decoder if one is set.
    fn start(&self) -> Result<(Process, String), DecodeError> {
        let process =
            Process::spawn(&self.settings.command).map_err(|_| DecodeError::Unavailable)?;
        let until = Instant::now()
            .checked_add(self.settings.start_budget)
            .unwrap_or_else(Instant::now);
        let Received::Body(body) = process.receive(until) else {
            return Err(DecodeError::Unavailable);
        };
        let name = (body.len() <= READY_BYTES_MAX)
            .then(|| ready_decoder(&body))
            .flatten()
            .ok_or(DecodeError::Unavailable)?;
        if self
            .settings
            .pinned
            .as_ref()
            .is_some_and(|pinned| *pinned != name)
        {
            return Err(DecodeError::Unavailable);
        }
        Ok((process, name))
    }

    /// Sends one request and waits for its reply.
    fn exchange(&self, state: &mut State, request: &Request) -> Result<Vec<i16>, DecodeError> {
        let bytes = request.encode().map_err(DecodeError::Unfit)?;
        let process = state.running.as_ref().ok_or(DecodeError::Unavailable)?;
        if !process.send(bytes) {
            return Err(DecodeError::Crashed);
        }
        let until = Instant::now()
            .checked_add(self.settings.decode_budget)
            .unwrap_or_else(Instant::now);
        match process.receive(until) {
            Received::Body(body) => match Reply::decode(&body) {
                Ok(Reply::Decoded { id, pcm })
                    if id == request.id
                        && pcm.len() == usize::try_from(request.samples).unwrap_or(0) =>
                {
                    Ok(pcm)
                }
                Ok(Reply::Refused { id }) if id == request.id => Err(DecodeError::Refused),
                Ok(_) | Err(_) => Err(DecodeError::Broken),
            },
            Received::Gone => Err(DecodeError::Crashed),
            Received::Late => Err(DecodeError::TimedOut),
        }
    }

    /// Counts an outcome; a sidecar that crashed, broke or hung is dropped (killed).
    fn settle(&self, state: &mut State, outcome: &Result<Vec<i16>, DecodeError>) {
        let counts = &mut state.counts;
        match outcome {
            Ok(_) => {
                counts.decoded = counts.decoded.saturating_add(1);
                state.failures = 0;
            }
            Err(DecodeError::Refused) => counts.refused = counts.refused.saturating_add(1),
            Err(DecodeError::Unavailable) => {
                counts.unavailable = counts.unavailable.saturating_add(1);
            }
            Err(DecodeError::TimedOut) => {
                counts.timeouts = counts.timeouts.saturating_add(1);
                state.running = None;
            }
            Err(DecodeError::Crashed | DecodeError::Broken) => {
                counts.crashes = counts.crashes.saturating_add(1);
                state.running = None;
                self.rest(state, Instant::now());
            }
            Err(DecodeError::Unfit(_)) => {}
        }
    }
}

impl Decode for Decoder {
    fn decode(&self, part: Part<'_>) -> Result<Vec<i16>, DecodeError> {
        let mut state = self.lock();
        let id = state.next_id;
        state.next_id = id.wrapping_add(1);
        let request = Request {
            id,
            pre_skip: part.pre_skip,
            samples: part.samples,
            packets: part.packets.to_vec(),
        };
        request.check().map_err(DecodeError::Unfit)?;
        let outcome = self
            .ensure(&mut state)
            .and_then(|()| self.exchange(&mut state, &request));
        self.settle(&mut state, &outcome);
        outcome
    }
}
