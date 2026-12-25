//! The native worker protocol: bytes a worker (or a host) sends on its pipe. A message that reads
//! must write back to the same bytes; a stream of messages must read one by one to an error,
//! never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_native::protocol::{decode, encode};
use shruti_native::wire::read_message;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(message) = decode(bytes) {
        assert_eq!(encode(&message).ok().as_deref(), Some(bytes), "canonical");
    }
    let mut stream = bytes;
    for _ in 0..64 {
        if read_message(&mut stream).is_err() {
            break;
        }
    }
});
