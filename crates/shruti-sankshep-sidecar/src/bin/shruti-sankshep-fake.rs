//! A decoder sidecar with the fake codec, for tests of supervision: it speaks the protocol and
//! misbehaves on purpose. `shruti-sankshep-fake [behaviour] [marker file]`:
//!
//! | Behaviour | What it does |
//! |---|---|
//! | `echo` (default) | decodes the fake codec |
//! | `crash` | exits with code 3 at the first part |
//! | `hang` | never answers a part |
//! | `garbage` | answers a part with bytes that are not a reply |
//! | `wrong-id` | answers another part's number |
//! | `crash-once` | crashes when the marker file is missing (and makes it), echoes after |
//! | `no-ready` | exits before saying ready |
//! | `other-name` | says ready as another decoder than `fake 1` |

use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use shruti_sankshep_sidecar::fake::answer;
use shruti_sankshep_sidecar::wire::{
    REQUEST_BYTES_MAX, Reply, Request, read_body, ready, write_framed,
};

/// The decoder this fake names when ready.
const NAME: &str = "fake 1";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let behaviour = arguments.next().unwrap_or_else(|| "echo".to_owned());
    let marker = arguments.next().map(PathBuf::from);
    let mut output = BufWriter::new(io::stdout().lock());
    let name = match behaviour.as_str() {
        "no-ready" => return ExitCode::from(4),
        "other-name" => "fake-other 2",
        _ => NAME,
    };
    if write_framed(&mut output, &ready(name)).is_err() {
        return ExitCode::from(1);
    }
    serve(&behaviour, marker.as_ref(), &mut output)
}

/// Answers parts until stdin closes.
fn serve(behaviour: &str, marker: Option<&PathBuf>, output: &mut dyn io::Write) -> ExitCode {
    let mut input = BufReader::new(io::stdin().lock());
    loop {
        let body = match read_body(&mut input, REQUEST_BYTES_MAX) {
            Ok(Some(body)) => body,
            Ok(None) => return ExitCode::SUCCESS,
            Err(_) => return ExitCode::from(1),
        };
        let Ok(request) = Request::decode(&body) else {
            return ExitCode::from(1);
        };
        let Some(bytes) = misbehave(behaviour, marker, &request) else {
            return ExitCode::from(3);
        };
        if write_framed(output, &bytes).is_err() {
            return ExitCode::from(1);
        }
    }
}

/// The bytes to answer with; `None` to crash.
fn misbehave(behaviour: &str, marker: Option<&PathBuf>, request: &Request) -> Option<Vec<u8>> {
    match behaviour {
        "crash" => None,
        "crash-once" => {
            let marker = marker?;
            if marker.exists() {
                Some(answer(request).encode())
            } else {
                let _made = std::fs::File::create(marker).map(|mut file| file.write_all(b"1"));
                None
            }
        }
        "hang" => loop {
            thread::sleep(Duration::from_secs(60));
        },
        "garbage" => Some(vec![9, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
        "wrong-id" => Some(
            Reply::Refused {
                id: request.id.wrapping_add(1),
            }
            .encode(),
        ),
        _ => Some(answer(request).encode()),
    }
}
