//! What the fields mean to a placer: their titles, the other names they are said by, and the
//! words that point to them. Raw as the host writes them, checked against the dictation's layout.

use std::collections::BTreeMap;

use shruti_core::{FieldId, FieldShape, Settings, normal_form};

/// Words of headings and terms, in their normal form, longest first.
type Phrases = Vec<Vec<String>>;

/// One field as the host describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldDescription {
    /// The field's id in the layout.
    pub id: String,
    /// The heading as written.
    pub title: String,
    /// Other names the heading is said by, in any language.
    pub other_names: Vec<String>,
    /// Words and phrases that point to this field.
    pub terms: Vec<String>,
}

/// Every field a placer may use, as the host describes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescriptionDraft {
    /// The fields, in the order they stand on the page.
    pub fields: Vec<FieldDescription>,
}

/// What can be wrong with a description.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DescriptionProblem {
    /// A field the layout does not have, or a group itself, by its position.
    UnknownField {
        /// The position in the description.
        position: u32,
    },
    /// A field described twice.
    Duplicate {
        /// The position of the second.
        position: u32,
    },
    /// A heading or term of more words than a heading may have.
    TooLong {
        /// The position of the field.
        position: u32,
    },
}

/// Words in the longest heading or term. Longer ones are refused: a heading is said briefly.
pub const PHRASE_WORDS_MAX: usize = 6;

/// One checked field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The field's id.
    pub id: FieldId,
    /// Its title and other names, as normal words.
    pub headings: Phrases,
    /// Its terms, as normal words.
    pub terms: Phrases,
}

/// A checked description: every field exists in the layout and takes words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Description {
    fields: Vec<Field>,
}

impl Description {
    /// Checks a draft against the settings' layout; returns every problem at once.
    pub fn check(
        draft: &DescriptionDraft,
        settings: &Settings,
    ) -> Result<Description, Vec<DescriptionProblem>> {
        let mut problems = Vec::new();
        let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
        let mut fields = Vec::with_capacity(draft.fields.len());
        for (position, described) in (0_u32..).zip(&draft.fields) {
            let id = FieldId(described.id.clone());
            if !takes_words(settings, &id) {
                problems.push(DescriptionProblem::UnknownField { position });
            }
            if seen.insert(described.id.as_str(), ()).is_some() {
                problems.push(DescriptionProblem::Duplicate { position });
            }
            let field = checked_field(described, id);
            if field
                .headings
                .iter()
                .chain(&field.terms)
                .any(|p| p.len() > PHRASE_WORDS_MAX)
            {
                problems.push(DescriptionProblem::TooLong { position });
            }
            fields.push(field);
        }
        if problems.is_empty() {
            Ok(Description { fields })
        } else {
            Err(problems)
        }
    }

    /// The fields, in page order.
    #[must_use]
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }
}

/// True when the layout has the field and words may go into it: not a group.
fn takes_words(settings: &Settings, id: &FieldId) -> bool {
    matches!(
        settings.layout().shape(id),
        Some(FieldShape::Plain | FieldShape::InRows)
    )
}

/// A field with its headings and terms in normal form, longest first.
fn checked_field(described: &FieldDescription, id: FieldId) -> Field {
    let headings = std::iter::once(&described.title).chain(&described.other_names);
    Field {
        id,
        headings: phrases(headings),
        terms: phrases(described.terms.iter()),
    }
}

/// Phrases as lists of normal words, without empty ones, longest first.
fn phrases<'a>(texts: impl Iterator<Item = &'a String>) -> Phrases {
    let mut all: Phrases = texts
        .map(|text| {
            text.split_whitespace()
                .map(normal_form)
                .filter(|w| !w.is_empty())
                .collect()
        })
        .filter(|words: &Vec<String>| !words.is_empty())
        .collect();
    all.sort_by(|one, other| other.len().cmp(&one.len()).then_with(|| one.cmp(other)));
    all.dedup();
    all
}
