//! The hearing of one part: which recognisers were asked, in the order of the settings, and what
//! they answered. Every recogniser gets its own time budget: a part is given up only after each
//! one in the order was really asked and failed, timed out or was refused (or answered that it
//! is out of service). The part's budget only bounds the wait for better or second answers once
//! one answer is in hand. Answers that come late or twice change nothing.

use crate::base::spoken::Spoken;
use crate::base::units::{Permille, RecogniserNo, TimeMs, WishId};
use crate::model::answer::WordTime;
use crate::model::phrase::NotHeardReason;

/// What one asked recogniser has done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskState {
    /// Its answer is awaited.
    Waiting,
    /// It answered, and the answer passed the checks.
    Heard {
        /// The text.
        text: Spoken,
        /// Its confidence.
        confidence: Option<Permille>,
        /// When each word was said; empty when the recogniser gave no times.
        times: Vec<WordTime>,
        /// The recogniser said its text is provisional.
        provisional: bool,
    },
    /// It answered with empty text: it heard nothing. The hearing ends; nobody else is asked.
    Silent,
    /// It failed, timed out, or its answer was refused.
    Failed,
}

/// One recogniser asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The recogniser.
    pub recogniser: RecogniserNo,
    /// The wish.
    pub wish: WishId,
    /// When it is given up on.
    pub until: TimeMs,
    /// What it has done.
    pub state: AskState,
}

/// The best answer and, when there is one, the second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// Who wrote the chosen text.
    pub recogniser: RecogniserNo,
    /// The chosen text.
    pub text: Spoken,
    /// Its confidence.
    pub confidence: Option<Permille>,
    /// When each of its words was said; empty when unknown.
    pub times: Vec<WordTime>,
    /// Its recogniser said the text is provisional.
    pub provisional: bool,
    /// The second hearing's text, when one came.
    pub second: Option<Spoken>,
    /// The third hearing's text, when one was asked about a dispute and came.
    pub third: Option<Spoken>,
    /// Who wrote the second text, with its confidence, word times and provisional mark.
    pub second_by: Option<SecondBy>,
}

/// The rest of the second hearing's answer, for when its text is chosen after all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecondBy {
    /// Who wrote it.
    pub recogniser: RecogniserNo,
    /// Its confidence.
    pub confidence: Option<Permille>,
    /// When each of its words was said; empty when unknown.
    pub times: Vec<WordTime>,
    /// Its recogniser said the text is provisional.
    pub provisional: bool,
}

impl Heard {
    /// The second hearing's answer as the chosen one, when it settles what the first misheard;
    /// unchanged when there is none. It stands as its own second hearing: it was heard twice,
    /// and nothing is left to compare.
    #[must_use]
    pub fn second_chosen(self) -> Heard {
        let (Some(text), Some(by)) = (self.second.clone(), self.second_by.clone()) else {
            return self;
        };
        Heard {
            recogniser: by.recogniser,
            second: Some(text.clone()),
            text,
            confidence: by.confidence,
            times: by.times.clone(),
            provisional: by.provisional,
            third: None,
            second_by: Some(by),
        }
    }
}

/// The hearing of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hearing {
    candidates: Vec<RecogniserNo>,
    next: usize,
    asks: Vec<Ask>,
    until: TimeMs,
    wanted: usize,
    escalated: bool,
}

impl Hearing {
    /// A hearing by `candidates` in order, wanting `wanted` answers, ending at `until`.
    #[must_use]
    pub fn new(candidates: Vec<RecogniserNo>, wanted: usize, until: TimeMs) -> Hearing {
        Hearing {
            candidates,
            next: 0,
            asks: Vec::new(),
            until,
            wanted: wanted.max(1),
            escalated: false,
        }
    }

    /// True when a third recogniser could still be asked: two answers are in hand and nothing
    /// awaited, another recogniser is left in the order, the part's budget has not ended, and
    /// no third was asked before.
    #[must_use]
    pub fn can_escalate(&self, now: TimeMs) -> bool {
        let heard = self.count(|state| matches!(state, AskState::Heard { .. }));
        let left = self.next < self.candidates.len();
        let quiet = self.waiting_count() == 0;
        !self.escalated
            && self.wanted == 2
            && heard == 2
            && left
            && quiet
            && !self.until.has_come(now)
    }

    /// Wants a third answer from now on, once. False when it may not (see `can_escalate`).
    pub fn escalate(&mut self, now: TimeMs) -> bool {
        if !self.can_escalate(now) {
            return false;
        }
        self.escalated = true;
        self.wanted = 3;
        true
    }

    /// How many more recognisers should be asked now.
    #[must_use]
    pub fn asks_due(&self, now: TimeMs) -> usize {
        if self.is_silent() || (self.has_answer() && self.until.has_come(now)) {
            return 0;
        }
        let in_hand = self.count(|state| !matches!(state, AskState::Failed));
        let left = self.candidates.len().saturating_sub(self.next);
        self.wanted.saturating_sub(in_hand).min(left)
    }

    /// The recogniser that would be asked next.
    #[must_use]
    pub fn peek_next(&self) -> Option<RecogniserNo> {
        self.candidates.get(self.next).copied()
    }

    /// The earliest moment an awaited ask is given up, if one is awaited.
    #[must_use]
    pub fn next_until(&self) -> Option<TimeMs> {
        let waiting = self
            .asks
            .iter()
            .filter(|ask| ask.state == AskState::Waiting);
        waiting.map(|ask| ask.until).min()
    }

    /// Asks answered with a valid text or still awaited.
    #[must_use]
    pub fn in_hand(&self) -> usize {
        self.count(|state| !matches!(state, AskState::Failed))
    }

    /// Asks awaiting an answer.
    #[must_use]
    pub fn waiting_count(&self) -> usize {
        self.count(|state| *state == AskState::Waiting)
    }

    /// True when it was set to want a second hearing. With one recogniser for the language no
    /// second hearing can come, and the phrase is shown as unchecked.
    #[must_use]
    pub fn wants_second(&self) -> bool {
        self.wanted > 1
    }

    /// The next recogniser to ask, recorded as asked under `wish` until `until`.
    pub fn ask_next(&mut self, wish: WishId, until: TimeMs) -> Option<RecogniserNo> {
        let recogniser = *self.candidates.get(self.next)?;
        self.next = self.next.saturating_add(1);
        let until = if self.has_answer() && until > self.until {
            self.until
        } else {
            until
        };
        self.asks.push(Ask {
            recogniser,
            wish,
            until,
            state: AskState::Waiting,
        });
        Some(recogniser)
    }

    /// The ask waiting under `wish`, when there is one.
    #[must_use]
    pub fn waiting(&self, wish: WishId) -> Option<&Ask> {
        self.asks
            .iter()
            .find(|ask| ask.wish == wish && ask.state == AskState::Waiting)
    }

    /// True when some ask, waiting or not, has this wish.
    #[must_use]
    pub fn knows(&self, wish: WishId) -> bool {
        self.asks.iter().any(|ask| ask.wish == wish)
    }

    /// Records what the recogniser of `wish` did. Only a waiting ask changes.
    /// Once an answer is in hand, the asks still awaited are waited for only until the part's
    /// budget ends, however long their own budget is.
    pub fn record(&mut self, wish: WishId, state: AskState) -> bool {
        let found = self.asks.iter_mut().find(|ask| ask.wish == wish);
        let recorded = match found {
            Some(ask) if ask.state == AskState::Waiting => {
                ask.state = state;
                true
            }
            Some(_) | None => false,
        };
        if recorded && self.has_answer() {
            let part_until = self.until;
            let waiting = self
                .asks
                .iter_mut()
                .filter(|ask| ask.state == AskState::Waiting);
            waiting.for_each(|ask| ask.until = ask.until.min(part_until));
        }
        recorded
    }

    /// Gives up on asks whose time has come; returns them.
    pub fn expire(&mut self, now: TimeMs) -> Vec<(RecogniserNo, WishId)> {
        let mut expired = Vec::new();
        for ask in self
            .asks
            .iter_mut()
            .filter(|ask| ask.state == AskState::Waiting)
        {
            if ask.until.has_come(now) {
                ask.state = AskState::Failed;
                expired.push((ask.recogniser, ask.wish));
            }
        }
        expired
    }

    /// True when nothing more will come: nobody is awaited and nobody more will be asked, or a
    /// recogniser heard nothing (the asks still awaited are then forgotten).
    #[must_use]
    pub fn is_done(&self, now: TimeMs) -> bool {
        let waiting = self.count(|state| *state == AskState::Waiting);
        self.is_silent() || (waiting == 0 && self.asks_due(now) == 0)
    }

    /// True once a recogniser answered that it heard nothing.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.count(|state| *state == AskState::Silent) > 0
    }

    /// The outcome, once done: the answer of the first recogniser in the order that heard the
    /// part, and the next one's as the second hearing. Ties cannot happen: the order is total.
    /// When no recogniser heard words but one heard nothing, the outcome is its empty text.
    pub fn outcome(&self) -> Result<Heard, NotHeardReason> {
        let mut heard = self.asks.iter().filter_map(|ask| match &ask.state {
            AskState::Heard {
                text,
                confidence,
                times,
                provisional,
            } => Some((ask.recogniser, text, *confidence, (times, *provisional))),
            AskState::Waiting | AskState::Silent | AskState::Failed => None,
        });
        let Some((recogniser, text, confidence, (times, provisional))) = heard.next() else {
            return self.silence().ok_or_else(|| self.reason_for_nothing());
        };
        let second = heard.next();
        let second_by = second.map(
            |(recogniser, _, confidence, (times, provisional))| SecondBy {
                recogniser,
                confidence,
                times: times.clone(),
                provisional,
            },
        );
        let third = heard.next().map(|(_, text, _, _)| text.clone());
        Ok(Heard {
            recogniser,
            text: text.clone(),
            confidence,
            times: times.clone(),
            provisional,
            second: second.map(|(_, text, _, _)| text.clone()),
            third: third.filter(|_| self.escalated),
            second_by,
        })
    }

    /// The empty text of the first recogniser that heard nothing, if one did.
    fn silence(&self) -> Option<Heard> {
        let silent = self.asks.iter().find(|ask| ask.state == AskState::Silent)?;
        Some(Heard {
            recogniser: silent.recogniser,
            text: Spoken::default(),
            confidence: None,
            times: Vec::new(),
            provisional: false,
            second: None,
            third: None,
            second_by: None,
        })
    }

    /// Why nothing was heard.
    fn reason_for_nothing(&self) -> NotHeardReason {
        if self.candidates.is_empty() {
            return NotHeardReason::NoRecogniser;
        }
        NotHeardReason::AllFailed
    }

    /// True once some recogniser's answer passed the checks.
    #[must_use]
    pub fn has_answer(&self) -> bool {
        self.count(|state| matches!(state, AskState::Heard { .. })) > 0
    }

    /// Asks in a state.
    fn count(&self, matches: impl Fn(&AskState) -> bool) -> usize {
        self.asks.iter().filter(|ask| matches(&ask.state)).count()
    }

    /// Wishes still awaited, to be forgotten when the hearing ends.
    #[must_use]
    pub fn waiting_wishes(&self) -> Vec<WishId> {
        let waiting = self
            .asks
            .iter()
            .filter(|ask| ask.state == AskState::Waiting);
        waiting.map(|ask| ask.wish).collect()
    }
}
