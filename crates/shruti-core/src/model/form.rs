//! Changes of form: a span of heard words written another way by a named rule of the engine,
//! such as "eighteen" as "18" or "millimetres" as "mm". A placer may name a rule for a span; the
//! core computes the written form itself and keeps the link to the words heard (guarantee 8).

use crate::base::spoken::Spoken;
use crate::encoding::reader::{Decode, DecodeError, Decoder};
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

/// A command spoken as a phrase of its own, by the language's command phrases and patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VoiceCommand {
    /// Take out the phrase before, and the command itself, as if neither had been said.
    UndoLast,
    /// "no, <word>": the last decisive word of the phrase before is replaced by the heard word,
    /// itself decisive. A pattern (`CommandPattern`), never a fixed phrase.
    CorrectLast,
    /// "change <a> to <b>": the last occurrence of the heard words `a` in the recent phrases is
    /// replaced by the heard words `b`. A pattern with a middle word.
    Change,
    /// "next row": the cursor moves to the next row of its group. A fixed phrase.
    NextRow,
    /// "go to <name>": the cursor moves to the field the language names so. A pattern.
    GoTo,
}

impl VoiceCommand {
    /// True when the command takes heard words after it and is written as a pattern; false when
    /// it is a fixed phrase.
    #[must_use]
    pub const fn takes_words(self) -> bool {
        match self {
            VoiceCommand::CorrectLast | VoiceCommand::Change | VoiceCommand::GoTo => true,
            VoiceCommand::UndoLast | VoiceCommand::NextRow => false,
        }
    }

    /// True when the command moves the cursor. Such a command cannot act at the end of a
    /// phrase: the words before it would be placed where the cursor stands after it.
    #[must_use]
    pub const fn moves_cursor(self) -> bool {
        match self {
            VoiceCommand::NextRow | VoiceCommand::GoTo => true,
            VoiceCommand::UndoLast | VoiceCommand::CorrectLast | VoiceCommand::Change => false,
        }
    }
}

/// A spoken command with heard words in it, as the host writes it: the phrase starts with
/// `prefix`, and for `VoiceCommand::Change` holds `middle` between its two runs of words, such as
/// `("change", "to")` for "change left to right". A phrase is a command only when the whole of it
/// fits the pattern, with at least one word in every run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPattern {
    /// The command.
    pub command: VoiceCommand,
    /// The words the phrase starts with, such as "go to".
    pub prefix: String,
    /// The words between the two runs of a change, such as "to"; empty for other commands.
    pub middle: String,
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

impl Decode for Rule {
    fn decode(input: &mut Decoder<'_>) -> Result<Rule, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(Rule::Number),
            2 => Ok(Rule::Unit),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for VoiceCommand {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            VoiceCommand::UndoLast => 1,
            VoiceCommand::CorrectLast => 2,
            VoiceCommand::Change => 3,
            VoiceCommand::NextRow => 4,
            VoiceCommand::GoTo => 5,
        });
    }
}

impl Decode for VoiceCommand {
    fn decode(input: &mut Decoder<'_>) -> Result<VoiceCommand, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(VoiceCommand::UndoLast),
            2 => Ok(VoiceCommand::CorrectLast),
            3 => Ok(VoiceCommand::Change),
            4 => Ok(VoiceCommand::NextRow),
            5 => Ok(VoiceCommand::GoTo),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for CommandPattern {
    fn encode(&self, out: &mut Encoder) {
        self.command.encode(out);
        out.text(&self.prefix);
        out.text(&self.middle);
    }
}

impl Decode for CommandPattern {
    fn decode(input: &mut Decoder<'_>) -> Result<CommandPattern, DecodeError> {
        let command = VoiceCommand::decode(input)?;
        let prefix = input.text()?;
        let middle = input.text()?;
        Ok(CommandPattern {
            command,
            prefix,
            middle,
        })
    }
}

impl Encode for Form {
    fn encode(&self, out: &mut Encoder) {
        self.rule.encode(out);
        self.span.encode(out);
        self.written.encode(out);
    }
}

impl Decode for Form {
    fn decode(input: &mut Decoder<'_>) -> Result<Form, DecodeError> {
        let rule = Rule::decode(input)?;
        let span = Span::decode(input)?;
        let written = Spoken::decode(input)?;
        Ok(Form {
            rule,
            span,
            written,
        })
    }
}
