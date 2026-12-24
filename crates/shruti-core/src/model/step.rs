//! A step: everything one command caused. Events are numbered and kept; live words, notes and
//! failures are not.

use crate::base::spoken::Spoken;
use crate::base::units::{PartNo, Samples, TimeMs};
use crate::model::event::Event;
use crate::model::outcome::{Answer, Failure};
use crate::model::wish::Wish;

/// Live words of an open part: the settled ones stand still, the moving ones may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveWords {
    /// The part.
    pub part: PartNo,
    /// Words two readings in a row agreed on.
    pub settled: Spoken,
    /// The words after them.
    pub moving: Spoken,
}

/// What the client should know that is not an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The engine cut a part at this length: its limit was reached, or the dictation paused.
    CutByEngine {
        /// The part.
        part: PartNo,
        /// Its length.
        length: Samples,
    },
    /// Send this part's sound again from this offset; the dictation was rebuilt.
    SendAgainFrom {
        /// The part.
        part: PartNo,
        /// The offset in the part.
        offset: Samples,
    },
}

/// Everything one command caused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The answer to the command.
    pub answer: Answer,
    /// New events, in order.
    pub events: Vec<Event>,
    /// New wishes.
    pub wishes: Vec<Wish>,
    /// New live words.
    pub live: Vec<LiveWords>,
    /// Notes for the client.
    pub notes: Vec<Note>,
    /// Faults of the world met on the way.
    pub failures: Vec<Failure>,
    /// The next moment something falls due by itself (a wish given up, a wait for missing sound
    /// over). The host sends a `Tick` then; earlier ticks change nothing. `None`: nothing waits.
    pub next_deadline: Option<TimeMs>,
}

impl Step {
    /// An empty step with this answer. Allocates nothing.
    #[must_use]
    pub const fn new(answer: Answer) -> Step {
        Step {
            answer,
            events: Vec::new(),
            wishes: Vec::new(),
            live: Vec::new(),
            notes: Vec::new(),
            failures: Vec::new(),
            next_deadline: None,
        }
    }
}
