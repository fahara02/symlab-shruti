//! Whether two runs of words are one sentence or two: the words a person typed and the words
//! said after them, or two parts the recogniser cut apart. One rule for every language, read from
//! the language's grammar (`grammar.rs`): its closed word classes and its head direction. This
//! file holds no word of any language; a test below checks that.
//!
//! The principle: two sentences written as two is never wrong, but a wrong join carries the
//! second into the first's field, or puts it under the first's "no". So the rule joins only
//! where the left side cannot end, or the right side cannot begin; everything else is two.
//!
//! The evidence, strongest first:
//! - **The left cannot end** on a determiner, an adposition, a conjunction, and in a
//!   head-initial language on an auxiliary or a negator: they need what follows. A sentence stop
//!   a recogniser wrote after such a word is not believed.
//! - **An answer closes**: a yes or no after a label (`:`, `-`, `?`) or after a word that does
//!   not govern it ("Paid? No", "Earlier repair no").
//! - **A command never joins**: the language's spoken commands, and a yes or no followed by a
//!   comma ("No, right").
//! - **The right cannot begin** with an adposition or a coordinator unless it holds a clause of
//!   its own, with an auxiliary in a head-initial language (an auxiliary or negator in a
//!   head-final one), or as a number and its units alone ("12 mm."). A clause of its own is a
//!   subject and an auxiliary, or in a head-final language a clause ending on one.
//! - **A word that needs a head** (a side said before its noun) takes the right's first word as
//!   its head when that word is no closed-class word and stands alone before the rest.
//! - **A noun phrase of one word after a determiner or negator** ("No visible") may lack its
//!   head: it joins only a right side of one word.
//! - **Case** counts only where the recogniser writes capitals: a capital in the middle of a
//!   text is a name, so it is no closed-class word; a small first letter, with no clause of its
//!   own and no word that opens a sentence, means the right goes on.
//! - **A pause** in the word times only adds evidence: where the text joins on weak evidence (a
//!   head, a one-word phrase, case) and the speaker paused, the two are kept apart and marked.

use crate::model::grammar::{Grammar, HeadDirection, WordClass};
use crate::model::language::Language;
use crate::model::spelling::{digit_value, folded};

/// A pause between two parts at least this long counts as evidence of two sentences.
pub const JOIN_PAUSE_MS: u64 = 700;

/// Letters that end a sentence when a word ends with one.
const SENTENCE_ENDS: [char; 8] = [
    '.', '?', '!', ';', '\u{0964}', '\u{0965}', '\u{3002}', '\u{061F}',
];
/// Letters after a label: a label and its answer ("Paid? No", "Pets: none").
const LABEL_ENDS: [char; 3] = [':', '?', '\u{061F}'];
/// Dashes that stand between a label and its answer when written apart ("Repaired - no").
const DASHES: [char; 3] = ['-', '\u{2013}', '\u{2014}'];
/// Commas: a yes or no followed by one is a reply ("No, right").
const COMMAS: [char; 3] = [',', '\u{060C}', '\u{3001}'];

/// One sentence or two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Join {
    /// One sentence: written with a space between.
    One,
    /// Two sentences: a sentence stop between them, or two items.
    Two,
    /// The evidence disagrees: kept apart, and the second is shown "to confirm".
    Unsure,
}

/// Why the rule decided as it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JoinReason {
    /// The left ends on a word that cannot end a sentence.
    LeftCannotEnd,
    /// The left ends on a word that needs a head, and the right begins with one.
    RightGivesHead,
    /// The right cannot begin a sentence.
    RightCannotBegin,
    /// The left ends with an answer: a yes or no that closes it.
    LeftIsAnswer,
    /// The right is a command.
    Command,
    /// The left can end and the right begins a sentence of its own.
    RightBegins,
    /// The text joins on weak evidence, and the speaker paused.
    PauseAgainstText,
}

/// The decision and its reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Joint {
    /// One sentence, two, or unsure.
    pub join: Join,
    /// Why.
    pub reason: JoinReason,
}

/// What stands between typed words and the words said after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AfterTyped {
    /// The decision.
    pub joint: Joint,
    /// What to write between them: a space, or the language's stop and a space (a stop of the
    /// rule, not a heard word). `None`: keep the said words in an item of their own, and show
    /// it "to confirm" when the joint is unsure.
    pub between: Option<String>,
}

/// One written word, as the rule sees it.
#[derive(Clone, Copy, Debug)]
struct Token {
    /// Its classes, as bits.
    classes: u16,
    /// It ends with a sentence stop.
    stop: bool,
    /// It ends with a label mark, or a dash stands after it.
    label: bool,
    /// It ends with a comma.
    comma: bool,
    /// Its first letter is a small letter.
    small: bool,
    /// It is a number by digits or by the language's number words.
    number: bool,
    /// It is one of the language's units.
    unit: bool,
}

impl Token {
    fn has(&self, class: WordClass) -> bool {
        self.classes & class.bit() != 0
    }

    fn any(&self, classes: &[WordClass]) -> bool {
        classes.iter().any(|class| self.has(*class))
    }

    /// In no closed class: a noun, a verb, an adjective or a name.
    fn open(&self) -> bool {
        self.classes == 0
    }
}

/// The words of a text as tokens. A dash written apart marks the word before as a label; a
/// capital in the middle of a cased text makes a name, in no class.
fn tokens(language: &Language, text: &str, cased: bool) -> Vec<Token> {
    let grammar = language.grammar();
    let mut found: Vec<Token> = Vec::new();
    for written in text.split_whitespace() {
        let one_spelling = folded(written);
        let raw = one_spelling.as_str();
        if !raw.chars().any(char::is_alphanumeric) {
            if raw.chars().any(|letter| DASHES.contains(&letter)) {
                if let Some(last) = found.last_mut() {
                    last.label = true;
                }
            }
            continue;
        }
        let after_stop = found.last().is_none_or(|last| last.stop);
        let first = raw.chars().find(|letter| letter.is_alphanumeric());
        let capital = first.is_some_and(char::is_uppercase);
        let small = first.is_some_and(char::is_lowercase);
        let name = cased && capital && !after_stop;
        let trimmed = raw.trim_end_matches(|letter: char| !letter.is_alphanumeric());
        let ending = raw.get(trimmed.len()..).unwrap_or_default();
        let number = raw.chars().any(|letter| digit_value(letter).is_some())
            || language.number_value(trimmed).is_some();
        let mut classes = if name { 0 } else { grammar.classes(trimmed) };
        if number {
            classes |= WordClass::Number.bit();
        }
        found.push(Token {
            classes,
            stop: ending.contains(SENTENCE_ENDS),
            label: ending.contains(LABEL_ENDS),
            comma: ending.contains(COMMAS),
            small,
            number,
            unit: language.names_unit(trimmed),
        });
    }
    found
}

/// What the left side's end allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    /// It cannot end here.
    CannotEnd,
    /// It ends on a word that needs a head.
    NeedsHead,
    /// It ends on a word that is a determiner and a pronoun: it may need a head.
    MayNeedHead,
    /// It ends on a phrase of one word after a determiner, negator or number.
    OneWordPhrase,
    /// It ends with an answer.
    Answer,
    /// It can end here.
    Ends,
}

fn left_end(grammar: &Grammar, left: &[Token]) -> Left {
    use WordClass::{
        Adposition, Answer, Auxiliary, Coordinator, Determiner, NeedsHead, Negator, Number,
        Pronoun, Subordinator,
    };
    let Some(last) = left.last() else {
        return Left::Ends;
    };
    let before = left.len().checked_sub(2).and_then(|at| left.get(at));
    if last.has(Answer) {
        let governs = [Auxiliary, Adposition, Subordinator, Coordinator];
        let governed = before.is_some_and(|word| !word.label && !word.stop && word.any(&governs));
        if !governed {
            return Left::Answer;
        }
    }
    let mut needs_more = vec![Determiner, Adposition, Coordinator, Subordinator];
    if grammar.head() == HeadDirection::Initial {
        needs_more.extend([Auxiliary, Negator]);
    }
    if last.any(&needs_more) {
        if last.has(Pronoun) {
            return if last.stop {
                Left::Ends
            } else {
                Left::MayNeedHead
            };
        }
        return Left::CannotEnd;
    }
    if last.stop {
        return Left::Ends;
    }
    if last.has(NeedsHead) {
        return Left::NeedsHead;
    }
    let run = left.iter().rev().take_while(|word| word.open()).count();
    let opener = left
        .len()
        .checked_sub(run.saturating_add(1))
        .and_then(|at| left.get(at));
    let opened = opener
        .is_some_and(|word| !word.label && !word.stop && word.any(&[Determiner, Negator, Number]));
    if run == 1 && opened {
        Left::OneWordPhrase
    } else {
        Left::Ends
    }
}

/// What the right side's beginning allows.
#[derive(Clone, Copy, Debug, Default)]
struct Right {
    /// It is a command.
    command: bool,
    /// It cannot begin a sentence, by its words.
    cannot_begin: bool,
    /// It goes on, by a small first letter in a cased text.
    small_goes_on: bool,
    /// Its first word is in no class, and stands alone before a closed-class word or the end.
    head_first: bool,
    /// It is one word in no class.
    one_word: bool,
    /// It is words in no class only.
    open_only: bool,
}

fn right_start(language: &Language, text: &str, right: &[Token], cased: bool) -> Right {
    use WordClass::{
        Adposition, Answer, Auxiliary, Coordinator, Determiner, Negator, Number, Pronoun,
        Subordinator,
    };
    let grammar = language.grammar();
    let command = language.command(text).is_some()
        || language.pattern(text).is_some()
        || right
            .first()
            .is_some_and(|word| word.has(Answer) && word.comma && right.len() > 1);
    // The first sentence of the right: up to a stop that is believed.
    let mut end = right.len();
    for (at, word) in right.iter().enumerate() {
        let believed = !word.any(&[Determiner, Adposition, Coordinator, Subordinator]);
        if word.stop && believed {
            end = at.saturating_add(1);
            break;
        }
    }
    let sentence = right.get(..end).unwrap_or(right);
    let Some(first) = sentence.first() else {
        return Right {
            command,
            ..Right::default()
        };
    };
    let nominal = |word: &Token| word.open() || word.any(&[Pronoun, Number]);
    let clause = match grammar.head() {
        HeadDirection::Initial => sentence.iter().enumerate().skip(1).any(|(at, word)| {
            let before = sentence.get(..at).unwrap_or_default();
            let governed = before
                .last()
                .is_some_and(|word| word.any(&[Adposition, Determiner, Auxiliary]));
            word.has(Auxiliary) && !governed && before.iter().any(nominal)
        }),
        HeadDirection::Final => sentence.last().is_some_and(|last| {
            let before = sentence.get(..sentence.len().saturating_sub(1));
            last.any(&[Auxiliary, Negator]) && before.is_some_and(|words| words.iter().any(nominal))
        }),
    };
    let predicate_first = match grammar.head() {
        HeadDirection::Initial => first.has(Auxiliary) && !sentence.iter().any(|w| w.label),
        HeadDirection::Final => first.any(&[Auxiliary, Negator]),
    };
    let measure = first.number
        && sentence.len() > 1
        && sentence.iter().skip(1).all(|word| word.unit || word.number);
    let joins_on = first.any(&[Adposition, Coordinator]) || predicate_first;
    let cannot_begin = !first.has(Answer) && ((joins_on && !clause) || measure);
    let opens = first.any(&[Determiner, Negator, Pronoun, Number, Answer, Subordinator]);
    let head_first = first.open() && sentence.get(1).is_none_or(|next| !next.open());
    // A statement of its own: a clause, or a noun phrase and an adposition phrase.
    let statement = clause
        || sentence.iter().enumerate().skip(1).any(|(at, word)| {
            let before = sentence.get(..at).unwrap_or_default();
            word.has(Adposition) && before.iter().any(Token::open)
        });
    let small_goes_on = cased && first.small && head_first && !opens && !statement;
    Right {
        command,
        cannot_begin,
        small_goes_on,
        head_first,
        one_word: sentence.len() == 1 && first.open(),
        open_only: sentence.iter().all(Token::open) && !clause,
    }
}

impl Language {
    /// Whether `right` goes on the sentence `left` ends with. `cased`: the recogniser (or the
    /// person) writes capitals, so case is evidence. `paused`: whether the speaker paused at
    /// least `JOIN_PAUSE_MS` between them, when the word times say; `None` when unknown.
    #[must_use]
    pub fn joint(&self, left: &str, right: &str, cased: bool, paused: Option<bool>) -> Joint {
        let grammar = self.grammar();
        let left_tokens = tokens(self, left, cased);
        let right_tokens = tokens(self, right, cased);
        let end = left_end(grammar, &left_tokens);
        let start = right_start(self, right, &right_tokens, cased);
        let (join, reason, weak) = decide(end, start);
        if join == Join::One && weak && paused == Some(true) {
            return Joint {
                join: Join::Unsure,
                reason: JoinReason::PauseAgainstText,
            };
        }
        Joint { join, reason }
    }

    /// What stands between words the person typed and the words said after them. Case counts
    /// only as the said words show it; there are no word times between typing and speech.
    #[must_use]
    pub fn after_typed(&self, typed: &str, said: &str) -> AfterTyped {
        let cased = said.chars().any(char::is_uppercase);
        let joint = self.joint(typed, said, cased, None);
        let stop = self.grammar().stop();
        let ends = typed.trim_end().ends_with(SENTENCE_ENDS);
        let space = char::from(b' ');
        let between = match joint.join {
            Join::One => Some(space.to_string()),
            Join::Two if ends => Some(space.to_string()),
            Join::Two if !stop.is_empty() => Some(stop.chars().chain([space]).collect()),
            Join::Two | Join::Unsure => None,
        };
        AfterTyped { joint, between }
    }
}

/// The decision table: one or two, why, and whether a join rests on weak evidence only.
fn decide(end: Left, start: Right) -> (Join, JoinReason, bool) {
    if start.command {
        return (Join::Two, JoinReason::Command, false);
    }
    let goes_on = |weak_head: bool| {
        if weak_head {
            (Join::One, JoinReason::RightGivesHead, true)
        } else if start.cannot_begin {
            (Join::One, JoinReason::RightCannotBegin, false)
        } else if start.small_goes_on {
            (Join::One, JoinReason::RightCannotBegin, true)
        } else {
            (Join::Two, JoinReason::RightBegins, false)
        }
    };
    match end {
        Left::CannotEnd => (Join::One, JoinReason::LeftCannotEnd, false),
        Left::Answer => (Join::Two, JoinReason::LeftIsAnswer, false),
        Left::NeedsHead => goes_on(start.head_first),
        Left::MayNeedHead => goes_on(start.open_only),
        Left::OneWordPhrase => goes_on(start.one_word),
        Left::Ends => goes_on(false),
    }
}

#[cfg(test)]
mod tests {
    /// The rule holds no word of any language: outside this test module, no string literal and
    /// no letter in a character literal.
    // covers: REQ-JOIN-005
    #[test]
    fn the_rule_names_no_word() {
        let source = include_str!("joining.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or_default();
        for line in code.lines() {
            let line = line.trim_start();
            if line.starts_with("//") {
                continue;
            }
            assert!(!line.contains('"'), "a string literal: {line}");
            let quoted: Vec<&str> = line.split('\'').collect();
            for inside in quoted.iter().skip(1).step_by(2) {
                assert!(
                    !inside.chars().any(char::is_alphabetic) || inside.starts_with('\\'),
                    "a letter: {line}"
                );
            }
        }
    }
}
