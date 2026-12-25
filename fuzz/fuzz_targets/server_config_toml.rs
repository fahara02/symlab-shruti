//! The server's config file in TOML (`shruti_serve::config::check`): any text is a list of
//! problems or a plan, never a panic. Nothing is started.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let environment = |name: &str| (name == "SHRUTI_FUZZ_TOKEN").then(|| "token".to_owned());
    let _plan = shruti_serve::config::check(text, &environment);
});
