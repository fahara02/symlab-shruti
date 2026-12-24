//! The byte form of the base units and of plain values.

use crate::base::spoken::Spoken;
use crate::base::units::{
    AmendmentNo, DurationMs, Epoch, ItemId, PartNo, Permille, QuestionId, RecogniserNo, Revision,
    SampleOffset, SampleRate, Samples, Seq, TimeMs, WishId,
};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};

impl Encode for u64 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(*self);
    }
}

impl Decode for u64 {
    fn decode(input: &mut Decoder<'_>) -> Result<u64, DecodeError> {
        input.u64()
    }
}

impl Encode for u32 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(*self));
    }
}

impl Decode for u32 {
    fn decode(input: &mut Decoder<'_>) -> Result<u32, DecodeError> {
        input.narrow()
    }
}

impl Encode for u16 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(*self));
    }
}

impl Decode for u16 {
    fn decode(input: &mut Decoder<'_>) -> Result<u16, DecodeError> {
        input.narrow()
    }
}

impl Encode for bool {
    fn encode(&self, out: &mut Encoder) {
        out.bool(*self);
    }
}

impl Decode for bool {
    fn decode(input: &mut Decoder<'_>) -> Result<bool, DecodeError> {
        input.bool()
    }
}

impl Encode for String {
    fn encode(&self, out: &mut Encoder) {
        out.text(self);
    }
}

impl Decode for String {
    fn decode(input: &mut Decoder<'_>) -> Result<String, DecodeError> {
        input.text()
    }
}

impl Encode for Spoken {
    fn encode(&self, out: &mut Encoder) {
        out.text(self.as_str());
    }
}

impl Decode for Spoken {
    fn decode(input: &mut Decoder<'_>) -> Result<Spoken, DecodeError> {
        input.text().map(Spoken::new)
    }
}

impl Encode for TimeMs {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for TimeMs {
    fn decode(input: &mut Decoder<'_>) -> Result<TimeMs, DecodeError> {
        input.u64().map(TimeMs)
    }
}

impl Encode for DurationMs {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for DurationMs {
    fn decode(input: &mut Decoder<'_>) -> Result<DurationMs, DecodeError> {
        input.u64().map(DurationMs)
    }
}

impl Encode for SampleOffset {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for SampleOffset {
    fn decode(input: &mut Decoder<'_>) -> Result<SampleOffset, DecodeError> {
        input.u64().map(SampleOffset)
    }
}

impl Encode for Samples {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for Samples {
    fn decode(input: &mut Decoder<'_>) -> Result<Samples, DecodeError> {
        input.u64().map(Samples)
    }
}

impl Encode for SampleRate {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for SampleRate {
    fn decode(input: &mut Decoder<'_>) -> Result<SampleRate, DecodeError> {
        input.narrow().map(SampleRate)
    }
}

impl Encode for PartNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for PartNo {
    fn decode(input: &mut Decoder<'_>) -> Result<PartNo, DecodeError> {
        input.narrow().map(PartNo)
    }
}

impl Encode for Seq {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for Seq {
    fn decode(input: &mut Decoder<'_>) -> Result<Seq, DecodeError> {
        input.u64().map(Seq)
    }
}

impl Encode for Revision {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for Revision {
    fn decode(input: &mut Decoder<'_>) -> Result<Revision, DecodeError> {
        input.u64().map(Revision)
    }
}

impl Encode for Epoch {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for Epoch {
    fn decode(input: &mut Decoder<'_>) -> Result<Epoch, DecodeError> {
        input.narrow().map(Epoch)
    }
}

impl Encode for WishId {
    fn encode(&self, out: &mut Encoder) {
        self.epoch.encode(out);
        out.u64(self.number);
    }
}

impl Decode for WishId {
    fn decode(input: &mut Decoder<'_>) -> Result<WishId, DecodeError> {
        let epoch = Epoch::decode(input)?;
        let number = input.u64()?;
        Ok(WishId { epoch, number })
    }
}

impl Encode for ItemId {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Decode for ItemId {
    fn decode(input: &mut Decoder<'_>) -> Result<ItemId, DecodeError> {
        input.u64().map(ItemId)
    }
}

impl Encode for QuestionId {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for QuestionId {
    fn decode(input: &mut Decoder<'_>) -> Result<QuestionId, DecodeError> {
        input.narrow().map(QuestionId)
    }
}

impl Encode for AmendmentNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for AmendmentNo {
    fn decode(input: &mut Decoder<'_>) -> Result<AmendmentNo, DecodeError> {
        input.narrow().map(AmendmentNo)
    }
}

impl Encode for RecogniserNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Decode for RecogniserNo {
    fn decode(input: &mut Decoder<'_>) -> Result<RecogniserNo, DecodeError> {
        input.narrow().map(RecogniserNo)
    }
}

impl Encode for Permille {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.get()));
    }
}

impl Decode for Permille {
    fn decode(input: &mut Decoder<'_>) -> Result<Permille, DecodeError> {
        let at = input.position();
        let value: u16 = input.narrow()?;
        Permille::new(value).ok_or(DecodeError::BadNumber { at })
    }
}
