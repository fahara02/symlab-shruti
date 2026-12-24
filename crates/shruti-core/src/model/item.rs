//! Items: pieces of placed text. The text of an item is built by the core from its spans, so no
//! item can hold a word that was not heard (guarantee 8). Each item has an owner (guarantee 9).

use crate::base::spoken::Spoken;
use crate::base::units::{ItemId, QuestionId, Revision};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::form::Form;
use crate::model::layout::FieldId;
use crate::model::words::Span;

/// Where an item stands.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// In a field; `row` from 1 for fields of a group, 0 otherwise.
    Field {
        /// The field.
        field: FieldId,
        /// The row.
        row: u32,
    },
    /// Shown to the person, not written in a field.
    NotPlaced,
    /// Said to steer the dictation, such as a spoken heading ("Comments:"): shown as an
    /// instruction, never written in a field, and still counted.
    Instruction,
}

/// How sure the placement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Certainty {
    /// Written as settled.
    Certain,
    /// Written, and shown to be checked.
    ToConfirm,
}

/// Who an item belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// The engine placed it and may change it.
    Engine,
    /// The person changed it; the engine never touches it again.
    Person,
}

/// A piece of placed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its id, the same while it lives.
    pub id: ItemId,
    /// Its owner.
    pub owner: Owner,
    /// Where it stands.
    pub place: Place,
    /// How sure the placement is.
    pub certainty: Certainty,
    /// The heard words it is made of, in order.
    pub spans: Vec<Span>,
    /// Its text: the words of its spans joined by one space.
    pub text: Spoken,
    /// Open questions whose words it holds or stands directly beside. Set by the core, never
    /// by a placer; while one is open the item is shown to confirm (guarantee 10).
    pub disputes: Vec<QuestionId>,
    /// Words written by a named rule of the engine; the text holds what the rule wrote.
    pub forms: Vec<Form>,
}

/// One change of a placement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new item.
    Added(Item),
    /// An item with the same id, changed.
    Replaced(Item),
    /// An item taken away.
    Removed(ItemId),
}

/// What changed on the page, applied as a whole or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The placement's number, from 1.
    pub revision: Revision,
    /// The changes.
    pub changes: Vec<Change>,
}

impl Encode for Place {
    fn encode(&self, out: &mut Encoder) {
        match self {
            Place::Field { field, row } => {
                out.tag(1);
                field.encode(out);
                out.u64(u64::from(*row));
            }
            Place::NotPlaced => out.tag(2),
            Place::Instruction => out.tag(3),
        }
    }
}

impl Decode for Place {
    fn decode(input: &mut Decoder<'_>) -> Result<Place, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => {
                let field = FieldId::decode(input)?;
                let row = input.narrow()?;
                Ok(Place::Field { field, row })
            }
            2 => Ok(Place::NotPlaced),
            3 => Ok(Place::Instruction),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for Certainty {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            Certainty::Certain => 1,
            Certainty::ToConfirm => 2,
        });
    }
}

impl Decode for Certainty {
    fn decode(input: &mut Decoder<'_>) -> Result<Certainty, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(Certainty::Certain),
            2 => Ok(Certainty::ToConfirm),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for Owner {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            Owner::Engine => 1,
            Owner::Person => 2,
        });
    }
}

impl Decode for Owner {
    fn decode(input: &mut Decoder<'_>) -> Result<Owner, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(Owner::Engine),
            2 => Ok(Owner::Person),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for Item {
    fn encode(&self, out: &mut Encoder) {
        self.id.encode(out);
        self.owner.encode(out);
        self.place.encode(out);
        self.certainty.encode(out);
        out.list(&self.spans);
        self.text.encode(out);
        out.list(&self.disputes);
        out.list(&self.forms);
    }
}

impl Decode for Item {
    fn decode(input: &mut Decoder<'_>) -> Result<Item, DecodeError> {
        Ok(Item {
            id: ItemId::decode(input)?,
            owner: Owner::decode(input)?,
            place: Place::decode(input)?,
            certainty: Certainty::decode(input)?,
            spans: input.list()?,
            text: Spoken::decode(input)?,
            disputes: input.list()?,
            forms: input.list()?,
        })
    }
}

impl Encode for Change {
    fn encode(&self, out: &mut Encoder) {
        match self {
            Change::Added(item) => {
                out.tag(1);
                item.encode(out);
            }
            Change::Replaced(item) => {
                out.tag(2);
                item.encode(out);
            }
            Change::Removed(id) => {
                out.tag(3);
                id.encode(out);
            }
        }
    }
}

impl Decode for Change {
    fn decode(input: &mut Decoder<'_>) -> Result<Change, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Item::decode(input).map(Change::Added),
            2 => Item::decode(input).map(Change::Replaced),
            3 => ItemId::decode(input).map(Change::Removed),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for Placement {
    fn encode(&self, out: &mut Encoder) {
        self.revision.encode(out);
        out.list(&self.changes);
    }
}

impl Decode for Placement {
    fn decode(input: &mut Decoder<'_>) -> Result<Placement, DecodeError> {
        let revision = Revision::decode(input)?;
        let changes = input.list()?;
        Ok(Placement { revision, changes })
    }
}
