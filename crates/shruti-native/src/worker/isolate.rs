//! What a worker does to itself before it loads a model, so that a fault inside the model's
//! runtime stays inside the worker:
//!
//! - its stdout is kept for the protocol alone, and what a native library prints to stdout goes
//!   to the worker's error output instead (Unix);
//! - the kernel is told to end this process first when memory runs out (Linux);
//! - its address space can be limited, so a runaway allocation fails here (Unix).
//!
//! Every step is best effort: one that the system refuses leaves the worker as it was.

use std::fs::File;
use std::io;

/// The out-of-memory score a worker gives itself: well above the host's 0, so the kernel picks
/// the worker and not the host (Linux; from -1000 to 1000).
const OOM_SCORE_ADJUST: &str = "500";

/// Bytes in a mebibyte.
const MEBIBYTE: u64 = 1024 * 1024;

/// Takes stdout for the protocol: returns a handle of its own on the same pipe, and sends what
/// anything else writes to stdout on to the error output.
///
/// # Errors
///
/// The system's error; the caller may go on with plain stdout.
#[cfg(unix)]
pub fn protocol_output() -> io::Result<File> {
    use std::os::fd::AsFd;
    let protocol = io::stdout().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdout(io::stderr().as_fd())?;
    Ok(File::from(protocol))
}

/// Takes stdout for the protocol. On this system stdout is shared with native libraries; a
/// library that prints there breaks the stream, and the host replaces the worker.
///
/// # Errors
///
/// The system's error.
#[cfg(not(unix))]
pub fn protocol_output() -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// Asks the kernel to end this process first when memory runs out. Linux only.
pub fn prefer_for_out_of_memory() {
    if cfg!(target_os = "linux") {
        let _written = std::fs::write("/proc/self/oom_score_adj", OOM_SCORE_ADJUST);
    }
}

/// Limits this process's address space to `mebibytes`.
///
/// # Errors
///
/// The system's error.
#[cfg(unix)]
pub fn limit_memory(mebibytes: u32) -> io::Result<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let bytes = u64::from(mebibytes).saturating_mul(MEBIBYTE);
    let limit = Rlimit {
        current: Some(bytes),
        maximum: Some(bytes),
    };
    setrlimit(Resource::As, limit).map_err(io::Error::from)
}

/// Limits this process's address space: not supported on this system.
///
/// # Errors
///
/// Always [`io::ErrorKind::Unsupported`].
#[cfg(not(unix))]
pub fn limit_memory(mebibytes: u32) -> io::Result<()> {
    let _bytes = u64::from(mebibytes).saturating_mul(MEBIBYTE);
    Err(io::Error::from(io::ErrorKind::Unsupported))
}
