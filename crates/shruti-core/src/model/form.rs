//! Changes of form: a span of heard words written another way by a named rule of the engine,
//! such as "eighteen" as "18" or "millimetres" as "mm". A placer may name a rule for a span; the
//! core computes the written form itself and keeps the link to the words heard (guarantee 8).

use crate::base::spoken::Spoken;
use crate::encoding::writer::{Encode, Encoder};
use crate::model::words::Span;

/// A rule of the engine that writes heard words another way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Spoken number words written as digits, by the language's number words.
    Number,
    /// One unit word written as the language's settings write it.
    Unit,
}

/// A command spoken as a phrase of its own, by the language's command phrases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VoiceCommand {
    /// Take out the phrase before, and the command itself, as if neither had been said.
    UndoLast,
}

/// A form a placer asks for: a rule for a span of one of its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProposedForm {
    /// The item, by its position in the proposal.
    pub item: u32,
    /// The rule.
    pub rule: Rule,
    /// The heard words it writes; inside one of the item's spans.
    pub span: Span,
}

/// A form applied to an item: the rule, the words, and what the rule wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    /// The rule.
    pub rule: Rule,
    /// The heard words.
    pub span: Span,
    /// What the rule wrote for them.
    pub written: Spoken,
}

impl Encode for Rule {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            Rule::Number => 1,
            Rule::Unit => 2,
        });
    }
}

impl Encode for VoiceCommand {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            VoiceCommand::UndoLast => 1,
        });
    }
}

impl Encode for Form {
    fn encode(&self, out: &mut Encoder) {
        self.rule.encode(out);
        self.span.encode(out);
        self.written.encode(out);
    }
}
