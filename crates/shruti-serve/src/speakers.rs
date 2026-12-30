//! Speaker turns on a dictation's parts and words (`[kantha]`), worked out at the hub's edge,
//! never in the engine: a `speakers` message after a part's phrase, or none.
//!
//! - [`Ears`]: what the worlds tell the speakers of each heard part: the recogniser's own
//!   speaker turns (its diarization, `diarize` on the recogniser), and, with a sidecar, the
//!   part's sound for it.
//! - With the cargo feature `kantha`, a desk ([`SpeakersParts`]) reads each committed phrase
//!   from the hub's watcher (it only queues it there), waits for the sidecar's answer for the
//!   part within its budget (or not at all, when the sidecar is busy, missing or failing), runs
//!   the dictation's Kantha resolver (host label > voiceprint > recogniser > Kantha's own
//!   clustering) and gives the hub the part's speakers without waiting for it. Nothing here
//!   ever holds a part's commit.
//! - [`wire`]: the message in JSON.

use std::sync::Arc;

use shruti_server::{Hub, Observe};

use crate::config::KanthaPlan;
use crate::marks::Marks;
use crate::metrics::Metrics;

#[cfg(feature = "kantha")]
mod desk;
mod heard;
#[cfg(feature = "kantha")]
mod resolve;
#[cfg(feature = "kantha")]
mod sidecar;
pub mod wire;

pub use heard::{Ears, SoundTap};

/// The speakers of a hub: the ears its worlds tell, and the desk that reads its phrases.
#[derive(Default)]
pub struct SpeakersParts {
    ears: Option<Arc<Ears>>,
    #[cfg(feature = "kantha")]
    desk: Option<Arc<desk::Desk>>,
}

impl SpeakersParts {
    /// Starts the speakers of a plan (its sidecar too): nothing without one, or without the
    /// cargo feature `kantha` (the config refuses `[kantha]` then).
    #[must_use]
    pub fn start(plan: Option<&KanthaPlan>, marks: &Arc<Marks>) -> SpeakersParts {
        let Some(plan) = plan else {
            return SpeakersParts::default();
        };
        start_with(plan, marks)
    }

    /// What the worlds tell the speakers, when they are on.
    #[must_use]
    pub fn ears(&self) -> Option<Arc<Ears>> {
        self.ears.clone()
    }

    /// The hub's watcher: the metrics, and the desk beside them when speakers are on.
    #[must_use]
    pub fn observer(&self, metrics: Arc<Metrics>) -> Arc<dyn Observe> {
        #[cfg(feature = "kantha")]
        if let Some(desk) = &self.desk {
            return Arc::new(desk::Watchers::new(metrics, Arc::clone(desk)));
        }
        metrics
    }

    /// Gives the desk the hub it sends speakers to (held weakly).
    pub fn connect(&self, hub: &Hub) {
        #[cfg(feature = "kantha")]
        if let Some(desk) = &self.desk {
            desk.connect(hub.downgrade());
        }
        let _no_desk = hub;
    }
}

/// Starts the ears and the desk of a plan.
#[cfg(feature = "kantha")]
fn start_with(plan: &KanthaPlan, marks: &Arc<Marks>) -> SpeakersParts {
    let ears = Arc::new(Ears::default());
    let desk = desk::Desk::start(plan, Arc::clone(&ears), Arc::clone(marks));
    SpeakersParts {
        ears: Some(ears),
        desk: Some(desk),
    }
}

/// Without the cargo feature `kantha` there are no speakers.
#[cfg(not(feature = "kantha"))]
fn start_with(_plan: &KanthaPlan, _marks: &Arc<Marks>) -> SpeakersParts {
    SpeakersParts::default()
}
