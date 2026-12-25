//! The layout: the fields words can be placed in. The core needs only their ids and which fields
//! repeat in rows (the fields of a group). What a field means is the placer's business.

use std::collections::{BTreeMap, BTreeSet};

use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{FIELD_DEPTH_MAX, FIELDS_MAX, WORD_LIST_MAX};
use crate::model::language::{name_is_valid, normal_phrase};
use crate::model::problem::SettingsProblem;

/// The id of a field, made by the host, unique in the layout.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldId(pub String);

/// A field as the host writes it. A field with fields of its own is a group: its fields repeat
/// in rows, and words go into the group's fields, never into the group itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldDraft {
    /// The field's id.
    pub id: String,
    /// The fields of a group; empty for a plain field.
    pub fields: Vec<FieldDraft>,
    /// The field takes a decisive word by itself: a side, a number whose unit the form shows,
    /// a yes or no. Only here may a decisive word be placed apart from the word after it.
    pub holds_alone: bool,
    /// Words recognisers should expect while the cursor stands in this field, added to the
    /// language's word list. Only the words written in the scripts of the part's language go
    /// with a hearing, so a field's words never cross into a language they do not belong to.
    pub words: Vec<String>,
    /// What the person calls this field, per language: `("en", "comments")`, for the spoken
    /// command "go to <name>".
    pub names: Vec<(String, String)>,
}

impl FieldDraft {
    /// A plain field.
    #[must_use]
    pub fn plain(id: &str) -> FieldDraft {
        FieldDraft {
            id: id.to_owned(),
            holds_alone: false,
            ..FieldDraft::default()
        }
    }

    /// A plain field that takes a decisive word by itself.
    #[must_use]
    pub fn alone(id: &str) -> FieldDraft {
        FieldDraft {
            id: id.to_owned(),
            holds_alone: true,
            ..FieldDraft::default()
        }
    }
}

/// A layout as the host writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutDraft {
    /// The fields in the order they stand on the page.
    pub fields: Vec<FieldDraft>,
}

/// What words may do with a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldShape {
    /// Words go in; there are no rows.
    Plain,
    /// A group: words go into its fields, not into it.
    Group,
    /// A field of a group: words go in, in a row from 1.
    InRows,
}

/// A checked layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    fields: BTreeMap<FieldId, FieldShape>,
    alone: BTreeSet<FieldId>,
    order: Vec<FieldId>,
    words: BTreeMap<FieldId, Vec<String>>,
    names: BTreeMap<(String, String), FieldId>,
}

impl Layout {
    /// Checks a layout without recursion: fields are walked with a list and a depth limit.
    pub(crate) fn check(draft: &LayoutDraft, problems: &mut Vec<SettingsProblem>) -> Layout {
        let mut layout = Layout::default();
        let mut pending: Vec<(&FieldDraft, u32)> =
            draft.fields.iter().rev().map(|f| (f, 1)).collect();
        let mut position: u32 = 0;
        while let Some((field, depth)) = pending.pop() {
            position = position.saturating_add(1);
            if u64::from(position) > FIELDS_MAX.default {
                problems.push(SettingsProblem::TooMany {
                    what: "fields",
                    max: FIELDS_MAX.default,
                });
                break;
            }
            layout.admit((field, depth), position, problems);
            if depth < FIELD_DEPTH_MAX {
                pending.extend(
                    field
                        .fields
                        .iter()
                        .rev()
                        .map(|inner| (inner, depth.saturating_add(1))),
                );
            } else if !field.fields.is_empty() {
                problems.push(SettingsProblem::TooDeep { position });
            }
        }
        layout
    }

    /// Records one field, reporting a bad or repeated id.
    fn admit(
        &mut self,
        (field, depth): (&FieldDraft, u32),
        position: u32,
        problems: &mut Vec<SettingsProblem>,
    ) {
        if !name_is_valid(&field.id) {
            problems.push(SettingsProblem::BadName { what: "field id" });
        }
        let shape = shape_of(field, depth);
        let id = FieldId(field.id.clone());
        if field.holds_alone && shape != FieldShape::Group {
            let _new = self.alone.insert(id.clone());
        }
        if self.fields.insert(id.clone(), shape).is_some() {
            problems.push(SettingsProblem::Duplicate {
                what: "field id",
                position,
            });
            return;
        }
        self.admit_words(field, (shape, position), problems);
        self.order.push(id);
    }

    /// Records a field's words and spoken names, reporting long lists, empty names, names of a
    /// group and a name given twice in one language.
    fn admit_words(
        &mut self,
        field: &FieldDraft,
        (shape, position): (FieldShape, u32),
        problems: &mut Vec<SettingsProblem>,
    ) {
        let id = FieldId(field.id.clone());
        let too_long =
            |length: usize| u64::try_from(length).unwrap_or(u64::MAX) > WORD_LIST_MAX.default;
        if too_long(field.words.len()) || too_long(field.names.len()) {
            let (what, max) = ("words or names of a field", WORD_LIST_MAX.default);
            problems.push(SettingsProblem::TooMany { what, max });
        }
        if !field.words.is_empty() {
            let _earlier = self.words.insert(id.clone(), field.words.clone());
        }
        for (code, name) in &field.names {
            let name = normal_phrase(name);
            if name.is_empty() || !name_is_valid(&name) || shape == FieldShape::Group {
                problems.push(SettingsProblem::BadName {
                    what: "spoken name of a field",
                });
            }
            if self
                .names
                .insert((code.clone(), name), id.clone())
                .is_some()
            {
                let what = "spoken name of a field";
                problems.push(SettingsProblem::Duplicate { what, position });
            }
        }
    }

    /// The words recognisers should expect in a field; empty for most fields.
    #[must_use]
    pub fn words_of(&self, field: &FieldId) -> &[String] {
        self.words.get(field).map_or(&[], Vec::as_slice)
    }

    /// The field a language calls by a spoken name, compared in normal form.
    #[must_use]
    pub fn field_named(&self, code: &str, name: &str) -> Option<&FieldId> {
        self.names.get(&(code.to_owned(), normal_phrase(name)))
    }

    /// The spoken names of fields in one language, in normal form, with their fields.
    pub(crate) fn names_in<'a>(
        &'a self,
        code: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a FieldId)> + 'a {
        let in_language = self.names.iter().filter(move |((at, _), _)| at == code);
        in_language.map(|((_, name), field)| (name.as_str(), field))
    }

    /// The field that takes words next after `field` in page order (`forward`), or before it;
    /// with no field, the first that takes words going forward and none going back.
    pub(crate) fn field_beside(&self, field: Option<&FieldId>, forward: bool) -> Option<&FieldId> {
        let takes = |id: &&FieldId| self.fields.get(*id) != Some(&FieldShape::Group);
        let Some(field) = field else {
            return self.order.iter().find(takes).filter(|_| forward);
        };
        let at = self.order.iter().position(|id| id == field)?;
        if forward {
            self.order.iter().skip(at.saturating_add(1)).find(takes)
        } else {
            self.order.iter().take(at).rev().find(takes)
        }
    }

    /// The language codes the spoken names of fields are given in.
    #[must_use]
    pub fn name_languages(&self) -> BTreeSet<&str> {
        self.names.keys().map(|(code, _)| code.as_str()).collect()
    }

    /// True when the field takes a decisive word by itself.
    #[must_use]
    pub fn holds_alone(&self, field: &FieldId) -> bool {
        self.alone.contains(field)
    }

    /// The shape of a field, or `None` when the layout has no such field.
    #[must_use]
    pub fn shape(&self, field: &FieldId) -> Option<FieldShape> {
        self.fields.get(field).copied()
    }

    /// The number of fields, groups and their fields included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// True when the layout has no field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// The shape a field gets from its depth and whether it holds fields.
fn shape_of(field: &FieldDraft, depth: u32) -> FieldShape {
    if depth > 1 {
        return FieldShape::InRows;
    }
    if field.fields.is_empty() {
        FieldShape::Plain
    } else {
        FieldShape::Group
    }
}

impl Encode for FieldId {
    fn encode(&self, out: &mut Encoder) {
        out.text(&self.0);
    }
}

impl Decode for FieldId {
    fn decode(input: &mut Decoder<'_>) -> Result<FieldId, DecodeError> {
        input.text().map(FieldId)
    }
}

impl Encode for Layout {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::try_from(self.order.len()).unwrap_or(u64::MAX));
        for id in &self.order {
            id.encode(out);
            let tag = match self.fields.get(id) {
                Some(FieldShape::Plain) | None => 0,
                Some(FieldShape::Group) => 1,
                Some(FieldShape::InRows) => 2,
            };
            out.tag(tag);
            out.bool(self.alone.contains(id));
            out.list(self.words_of(id));
            let names = self.names_of(id);
            out.u64(u64::try_from(names.len()).unwrap_or(u64::MAX));
            for (code, name) in &names {
                out.text(code);
                out.text(name);
            }
        }
    }
}

impl Layout {
    /// Reads a layout as `encode` wrote it, without checking it: see `recheck`.
    pub(crate) fn decoded(input: &mut Decoder<'_>) -> Result<Layout, DecodeError> {
        let entries = input.list_with(|input| {
            let id = FieldId::decode(input)?;
            let at = input.position();
            let shape = match input.tag()? {
                0 => FieldShape::Plain,
                1 => FieldShape::Group,
                2 => FieldShape::InRows,
                _ => return Err(DecodeError::BadTag { at }),
            };
            let alone = input.bool()?;
            let words: Vec<String> = input.list()?;
            let at = input.position();
            let names = input.list_with(|input| Ok((input.text()?, input.text()?)))?;
            if !names
                .windows(2)
                .all(|pair| matches!(pair, [one, next] if one < next))
            {
                return Err(DecodeError::NotCanonical { at });
            }
            Ok((id, shape, alone, (words, names)))
        })?;
        let mut layout = Layout::default();
        for (id, shape, alone, (words, names)) in entries {
            if alone {
                let _new = layout.alone.insert(id.clone());
            }
            if !words.is_empty() {
                let _earlier = layout.words.insert(id.clone(), words);
            }
            for name in names {
                let _earlier = layout.names.insert(name, id.clone());
            }
            let _earlier = layout.fields.insert(id.clone(), shape);
            layout.order.push(id);
        }
        Ok(layout)
    }

    /// Checks a layout read back from bytes: it must be the layout its own fields check to.
    pub(crate) fn recheck(&self, problems: &mut Vec<SettingsProblem>) {
        let rule = "a layout is the one its fields check to";
        match self.draft() {
            Some(draft) if Layout::check(&draft, problems) == *self => {}
            Some(_) | None => problems.push(SettingsProblem::Inconsistent { rule }),
        }
    }

    /// The spoken names of a field, as (language code, name) in their order.
    fn names_of(&self, field: &FieldId) -> Vec<(String, String)> {
        let named = self.names.iter().filter(|(_, id)| *id == field);
        named.map(|(key, _)| key.clone()).collect()
    }

    /// The draft this layout was checked from; `None` when a field of a group has no group.
    pub(crate) fn draft(&self) -> Option<LayoutDraft> {
        let mut fields: Vec<FieldDraft> = Vec::new();
        for id in &self.order {
            let field = FieldDraft {
                id: id.0.clone(),
                fields: Vec::new(),
                holds_alone: self.alone.contains(id),
                words: self.words_of(id).to_vec(),
                names: self.names_of(id),
            };
            match self.fields.get(id)? {
                FieldShape::Plain | FieldShape::Group => fields.push(field),
                FieldShape::InRows => fields.last_mut()?.fields.push(field),
            }
        }
        Some(LayoutDraft { fields })
    }
}

/// A field as an event holds it: its own values, then its fields, which hold none (a layout is
/// checked to be at most a group of fields deep before a field is added).
impl Encode for FieldDraft {
    fn encode(&self, out: &mut Encoder) {
        encode_own(self, out);
        out.u64(u64::try_from(self.fields.len()).unwrap_or(u64::MAX));
        for inner in &self.fields {
            encode_own(inner, out);
        }
    }
}

impl Decode for FieldDraft {
    fn decode(input: &mut Decoder<'_>) -> Result<FieldDraft, DecodeError> {
        let mut field = decode_own(input)?;
        field.fields = input.list_with(decode_own)?;
        Ok(field)
    }
}

/// A field's own values: id, whether it holds a decisive word alone, words and spoken names.
fn encode_own(field: &FieldDraft, out: &mut Encoder) {
    out.text(&field.id);
    out.bool(field.holds_alone);
    out.list(&field.words);
    out.u64(u64::try_from(field.names.len()).unwrap_or(u64::MAX));
    for (code, name) in &field.names {
        out.text(code);
        out.text(name);
    }
}

/// Reads a field's own values as `encode_own` wrote them; it holds no fields yet.
fn decode_own(input: &mut Decoder<'_>) -> Result<FieldDraft, DecodeError> {
    Ok(FieldDraft {
        id: input.text()?,
        holds_alone: input.bool()?,
        words: input.list()?,
        names: input.list_with(|input| Ok((input.text()?, input.text()?)))?,
        fields: Vec::new(),
    })
}
