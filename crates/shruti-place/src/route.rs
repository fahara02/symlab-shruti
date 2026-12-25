//! The rules that send each sentence to a field, without a model. In order:
//! 1. A cursor set to "only here" takes everything.
//! 2. A sentence that is nothing but a field's heading, as titled or by another name, makes that
//!    field the current one; its own words are shown as an instruction, never written in a field.
//! 3. While a heading is current, sentences go to its field.
//! 4. Otherwise a sentence goes to the field whose terms it holds most often; a tie goes to the
//!    field that stands first on the page.
//! 5. Otherwise it goes to the cursor's field, to be confirmed; with no cursor it is not placed.
//!
//! A sentence that waits in the core's question about a heading misheard is shown, not placed,
//! and every sentence after it is routed to be confirmed until the next heading: where it goes
//! depends on the person's answer. A sentence that is a text command ("new line", "full stop")
//! goes where the sentence before it went, so the mark stands in that item's text.

use std::collections::BTreeSet;

use shruti_core::{Certainty, FieldId, FieldShape, Focus, Layout, Place, Source};

use crate::describe::{Description, Field};
use crate::words::Word;

/// A sentence and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routed<'a> {
    /// The words.
    pub words: &'a [Word],
    /// Where they go.
    pub place: Place,
    /// How sure the rule is.
    pub certainty: Certainty,
}

/// What the rules read besides the words.
#[derive(Clone, Copy, Debug)]
pub struct RouteContext<'a> {
    /// The fields described.
    pub description: &'a Description,
    /// The layout, for rows.
    pub layout: &'a Layout,
    /// The person's cursor.
    pub focus: &'a Focus,
    /// Words of open questions about a heading misheard.
    pub near_headings: &'a BTreeSet<(Source, u32)>,
    /// Words of phrases that are, as a whole, text commands of their language.
    pub text_commands: &'a BTreeSet<(Source, u32)>,
}

/// Sends every sentence to its place.
#[must_use]
pub fn route<'a>(sentences: &[&'a [Word]], context: RouteContext<'_>) -> Vec<Routed<'a>> {
    let mut walk = Walk {
        current: None,
        in_doubt: false,
        last: None,
    };
    sentences
        .iter()
        .map(|sentence| walk.route(sentence, context))
        .collect()
}

/// What the sentences before have set: the current heading, and whether a heading misheard
/// waits for the person's answer.
struct Walk<'d> {
    current: Option<&'d Field>,
    in_doubt: bool,
    last: Option<(Place, Certainty)>,
}

impl<'d> Walk<'d> {
    /// Where one sentence goes, after the sentences before it; remembered for a text command.
    fn route<'a>(&mut self, sentence: &'a [Word], context: RouteContext<'d>) -> Routed<'a> {
        let last = self
            .last
            .take()
            .filter(|_| all_in(sentence, context.text_commands));
        let routed = match last {
            Some((place, certainty)) => Routed {
                words: sentence,
                place,
                certainty,
            },
            None => self.route_new(sentence, context),
        };
        self.last = Some((routed.place.clone(), routed.certainty));
        routed
    }

    /// Where a sentence that is no text command after another goes.
    fn route_new<'a>(&mut self, sentence: &'a [Word], context: RouteContext<'d>) -> Routed<'a> {
        if let Some(only) = context.focus.field.as_ref().filter(|_| context.focus.only) {
            return to_field(sentence, only, Certainty::Certain, context);
        }
        if all_in(sentence, context.near_headings) {
            self.in_doubt = true;
            return Routed {
                words: sentence,
                place: Place::NotPlaced,
                certainty: Certainty::ToConfirm,
            };
        }
        if let Some(field) = heading_of(sentence, context.description) {
            self.current = Some(field);
            self.in_doubt = false;
            return Routed {
                words: sentence,
                place: Place::Instruction,
                certainty: Certainty::Certain,
            };
        }
        let mut routed = route_one(sentence, self.current, context);
        if self.in_doubt {
            routed.certainty = Certainty::ToConfirm;
        }
        routed
    }
}

/// True when the sentence has words and every one is in the set.
fn all_in(sentence: &[Word], words: &BTreeSet<(Source, u32)>) -> bool {
    !sentence.is_empty()
        && sentence
            .iter()
            .all(|word| words.contains(&(word.source, word.index)))
}

/// Where one sentence goes when it is not a heading.
fn route_one<'a>(
    sentence: &'a [Word],
    current: Option<&Field>,
    context: RouteContext<'_>,
) -> Routed<'a> {
    if let Some(field) = current.or_else(|| best_by_terms(sentence, context.description)) {
        return to_field(sentence, &field.id, Certainty::Certain, context);
    }
    match &context.focus.field {
        Some(field) => to_field(sentence, field, Certainty::ToConfirm, context),
        None => Routed {
            words: sentence,
            place: Place::NotPlaced,
            certainty: Certainty::ToConfirm,
        },
    }
}

/// The sentence routed to a field, with the row the layout asks for.
fn to_field<'a>(
    sentence: &'a [Word],
    field: &FieldId,
    certainty: Certainty,
    context: RouteContext<'_>,
) -> Routed<'a> {
    let row = match context.layout.shape(field) {
        Some(FieldShape::InRows) => context.focus.row.max(1),
        Some(FieldShape::Plain | FieldShape::Group) | None => 0,
    };
    Routed {
        words: sentence,
        place: Place::Field {
            field: field.clone(),
            row,
        },
        certainty,
    }
}

/// The field whose heading the sentence is, word for word.
fn heading_of<'a>(sentence: &[Word], description: &'a Description) -> Option<&'a Field> {
    let normals: Vec<&str> = sentence.iter().map(|word| word.normal.as_str()).collect();
    description.fields().iter().find(|field| {
        field.headings.iter().any(|heading| {
            heading
                .iter()
                .map(String::as_str)
                .eq(normals.iter().copied())
        })
    })
}

/// The field whose terms the sentence holds most often, if it holds any.
fn best_by_terms<'a>(sentence: &[Word], description: &'a Description) -> Option<&'a Field> {
    let normals: Vec<&str> = sentence.iter().map(|word| word.normal.as_str()).collect();
    let mut best: Option<(&Field, usize)> = None;
    for field in description.fields() {
        let hits: usize = field
            .terms
            .iter()
            .map(|term| occurrences(&normals, term))
            .sum();
        if hits > 0 && best.is_none_or(|(_, most)| hits > most) {
            best = Some((field, hits));
        }
    }
    best.map(|(field, _)| field)
}

/// How often a phrase stands in the words, word for word.
fn occurrences(words: &[&str], phrase: &[String]) -> usize {
    if phrase.is_empty() {
        return 0;
    }
    words
        .windows(phrase.len())
        .filter(|window| window.iter().copied().eq(phrase.iter().map(String::as_str)))
        .count()
}
