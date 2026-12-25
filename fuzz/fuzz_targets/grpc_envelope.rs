//! A gRPC client's envelope: protobuf bytes decoded by prost, then read into the hub's message
//! (`proto::messages::client_frame`). Typed problems, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use prost::Message as _;
use shruti_serve::proto::messages::client_frame;
use shruti_serve::proto::v1::ClientEnvelope;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(envelope) = ClientEnvelope::decode(bytes) {
        let _frame = client_frame(envelope);
    }
});
