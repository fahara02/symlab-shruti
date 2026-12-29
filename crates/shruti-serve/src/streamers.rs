//! Streaming recognisers of the file, for the live pass only: `kind = "scribe-realtime"` and
//! `kind = "soniox"`, each with its key in an environment variable. A streamer hears each open
//! part's sound as it arrives and gives live words while the speaker speaks; it never hears a
//! part for the record, so it must say `live = true` and no profile or router may name it.
//!
//! ```toml
//! [recognisers.live]
//! kind = "soniox"              # or "scribe-realtime"
//! key_env = "SONIOX_KEY"
//! live = true                  # required
//! keyterms_max = 100           # the most key terms each stream is sent
//! daily_seconds = 36000        # optional: seconds of sound a day it may be sent
//! tenant_daily_seconds = 7200  # optional: seconds a day for one tenant
//! ```
//!
//! Over a budget the live pass of that dictation stops (no live words); the record path is not
//! touched.

use serde::Deserialize;
use shruti_hear::Secret;
use shruti_setu::providers::scribe_realtime::{ScribeRealtime, ScribeRealtimeSettings};
use shruti_setu::providers::soniox::{Soniox, SonioxSettings};
use shruti_setu::{SpendLimits, StreamSetupError, Streamer};

use crate::live_feed::LiveStreamer;

/// Key terms a stream is sent when `keyterms_max` is not given.
pub const STREAM_KEYTERMS_DEFAULT: usize = 100;

/// One streamer's section (`scribe-realtime` or `soniox`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamerSection {
    /// The environment variable holding the key.
    key_env: String,
    /// The model; the service's own default when not given.
    model: Option<String>,
    /// Another address (a proxy, or a test server).
    address: Option<String>,
    /// The most key terms each stream is sent.
    keyterms_max: Option<usize>,
    /// Seconds of sound a day it may be sent.
    daily_seconds: Option<u64>,
    /// Seconds of sound a day one tenant may send it.
    tenant_daily_seconds: Option<u64>,
    /// Whether it reads live words: it must.
    #[serde(default)]
    live: bool,
}

/// Which service, set up.
#[derive(Clone, Debug)]
enum Service {
    /// ElevenLabs Scribe Realtime.
    ScribeRealtime(Box<ScribeRealtimeSettings>),
    /// Soniox real-time recognition.
    Soniox(Box<SonioxSettings>),
}

/// A streamer, set up and not yet made.
#[derive(Clone, Debug)]
pub struct StreamerPlan {
    service: Service,
    keyterms_max: usize,
    limits: SpendLimits,
}

impl StreamerPlan {
    /// The streamer, shared by every dictation's live pass; `None` when it cannot be made
    /// (the system's trusted roots cannot be read).
    #[must_use]
    pub fn start(&self) -> Option<LiveStreamer> {
        let streamer = self.streamer().ok()?;
        Some(LiveStreamer::new(streamer, self.limits.clone()).with_keyterms_max(self.keyterms_max))
    }

    /// The service's streamer.
    fn streamer(&self) -> Result<Box<dyn Streamer>, StreamSetupError> {
        Ok(match &self.service {
            Service::ScribeRealtime(settings) => {
                Box::new(ScribeRealtime::new((**settings).clone())?)
            }
            Service::Soniox(settings) => Box::new(Soniox::new((**settings).clone())?),
        })
    }
}

/// The plan of a streamer section of kind `kind`, its key read from the environment. The
/// streamer is made once to check it.
///
/// # Errors
///
/// No `live = true`, a key that is not set, a bad model or address; never the key itself.
pub fn plan(
    kind: &str,
    section: &StreamerSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<StreamerPlan, String> {
    if !section.live {
        return Err("live: a streamer reads live words only; say live = true".to_owned());
    }
    let variable = &section.key_env;
    let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
    let key = Secret::new(key).map_err(|why| format!("key_env: {why:?}"))?;
    let service = match kind {
        "soniox" => Service::Soniox(Box::new(soniox(section, key)?)),
        _ => Service::ScribeRealtime(Box::new(scribe_realtime(section, key)?)),
    };
    let plan = StreamerPlan {
        service,
        keyterms_max: section.keyterms_max.unwrap_or(STREAM_KEYTERMS_DEFAULT),
        limits: limits(kind, section),
    };
    let _usable = plan.streamer().map_err(|why| why.to_string())?;
    Ok(plan)
}

/// The daily budget: the streamer is metered under its service's name when either limit is
/// given.
fn limits(kind: &str, section: &StreamerSection) -> SpendLimits {
    let mut limits = SpendLimits::default();
    if section.daily_seconds.is_some() || section.tenant_daily_seconds.is_some() {
        limits = limits.provider(kind, section.daily_seconds.unwrap_or(u64::MAX));
    }
    if let Some(seconds) = section.tenant_daily_seconds {
        limits = limits.per_tenant(seconds);
    }
    limits
}

/// Scribe Realtime's settings.
fn scribe_realtime(
    section: &StreamerSection,
    key: Secret,
) -> Result<ScribeRealtimeSettings, String> {
    let shown = |field: &'static str| move |why: StreamSetupError| format!("{field}: {why}");
    let mut settings = ScribeRealtimeSettings::new(key);
    if let Some(model) = &section.model {
        settings = settings.with_model(model).map_err(shown("model"))?;
    }
    if let Some(address) = &section.address {
        settings = settings.with_address(address).map_err(shown("address"))?;
    }
    Ok(settings)
}

/// Soniox's settings.
fn soniox(section: &StreamerSection, key: Secret) -> Result<SonioxSettings, String> {
    let shown = |field: &'static str| move |why: StreamSetupError| format!("{field}: {why}");
    let mut settings = SonioxSettings::new(key);
    if let Some(model) = &section.model {
        settings = settings.with_model(model).map_err(shown("model"))?;
    }
    if let Some(address) = &section.address {
        settings = settings.with_address(address).map_err(shown("address"))?;
    }
    Ok(settings)
}
