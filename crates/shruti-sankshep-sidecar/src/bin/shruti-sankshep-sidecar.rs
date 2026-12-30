//! The Sankshep decoder sidecar: reads parts from stdin, decodes each one's Opus packets with the
//! pinned libopus (feature `libopus`), and writes its 16 kHz samples to stdout. One part at a
//! time; it leaves when stdin closes. Its stdout carries only the protocol (`docs/sankshep.md`);
//! it never prints sound. Built without `libopus`, it says so on stderr and exits with code 2.

use std::process::ExitCode;

#[cfg(feature = "libopus")]
fn main() -> ExitCode {
    decode::run()
}

#[cfg(not(feature = "libopus"))]
fn main() -> ExitCode {
    use std::io::Write as _;
    let message = b"shruti-sankshep-sidecar: built without the `libopus` feature; no decoder\n";
    let _said = std::io::stderr().write_all(message);
    ExitCode::from(2)
}

#[cfg(feature = "libopus")]
mod decode {
    use std::io::{self, BufReader, BufWriter};
    use std::process::ExitCode;

    use opus::{Channels, Decoder};
    use shruti_sankshep_sidecar::fake::trimmed;
    use shruti_sankshep_sidecar::wire::{
        REQUEST_BYTES_MAX, Reply, Request, read_body, ready, write_framed,
    };

    /// The most samples one packet decodes to at 16 kHz: 120 ms.
    const PACKET_SAMPLES_MAX: usize = 1_920;

    /// Serves parts until stdin closes; code 1 when a stream fails.
    pub(super) fn run() -> ExitCode {
        let mut input = BufReader::new(io::stdin().lock());
        let mut output = BufWriter::new(io::stdout().lock());
        let name = format!("libopus {}", version_number(opus::version()));
        if write_framed(&mut output, &ready(&name)).is_err() {
            return ExitCode::from(1);
        }
        loop {
            let body = match read_body(&mut input, REQUEST_BYTES_MAX) {
                Ok(Some(body)) => body,
                Ok(None) => return ExitCode::SUCCESS,
                Err(_) => return ExitCode::from(1),
            };
            let reply = match Request::decode(&body) {
                Ok(request) => answer(&request),
                Err(_) => return ExitCode::from(1),
            };
            if write_framed(&mut output, &reply.encode()).is_err() {
                return ExitCode::from(1);
            }
        }
    }

    /// `1.6.1` of `libopus 1.6.1` (or the whole string when it has no number).
    fn version_number(version: &str) -> &str {
        version.rsplit(' ').next().unwrap_or(version)
    }

    /// One part: a fresh decoder, every packet in order, then the pre-skip and the end trimmed.
    fn answer(request: &Request) -> Reply {
        let id = request.id;
        let Ok(mut decoder) = Decoder::new(16_000, Channels::Mono) else {
            return Reply::Refused { id };
        };
        let mut decoded = Vec::new();
        let mut frame = vec![0_i16; PACKET_SAMPLES_MAX];
        for packet in &request.packets {
            match decoder.decode(packet, &mut frame, false) {
                Ok(count) => decoded.extend_from_slice(frame.get(..count).unwrap_or_default()),
                Err(_) => return Reply::Refused { id },
            }
        }
        trimmed(&decoded, request.pre_skip, request.samples)
            .map_or(Reply::Refused { id }, |pcm| Reply::Decoded { id, pcm })
    }
}
