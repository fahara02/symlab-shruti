//! The byte form of the base units and of plain values.

use crate::base::spoken::Spoken;
use crate::base::units::{
    AmendmentNo, DurationMs, Epoch, ItemId, PartNo, Permille, QuestionId, RecogniserNo, Revision,
    SampleOffset, SampleRate, Samples, Seq, TimeMs, WishId,
};
use crate::encoding::writer::{Encode, Encoder};

impl Encode for u64 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(*self);
    }
}

impl Encode for u32 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(*self));
    }
}

impl Encode for u16 {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(*self));
    }
}

impl Encode for bool {
    fn encode(&self, out: &mut Encoder) {
        out.bool(*self);
    }
}

impl Encode for String {
    fn encode(&self, out: &mut Encoder) {
        out.text(self);
    }
}

impl Encode for Spoken {
    fn encode(&self, out: &mut Encoder) {
        out.text(self.as_str());
    }
}

impl Encode for TimeMs {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for DurationMs {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for SampleOffset {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for Samples {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for SampleRate {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for PartNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for Seq {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for Revision {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for Epoch {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for WishId {
    fn encode(&self, out: &mut Encoder) {
        self.epoch.encode(out);
        out.u64(self.number);
    }
}

impl Encode for ItemId {
    fn encode(&self, out: &mut Encoder) {
        out.u64(self.0);
    }
}

impl Encode for QuestionId {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for AmendmentNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for RecogniserNo {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.0));
    }
}

impl Encode for Permille {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.get()));
    }
}
