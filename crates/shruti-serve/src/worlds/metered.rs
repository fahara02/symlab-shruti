//! A dictation's recogniser as the hub runs it: every hearing counted and timed by the
//! recogniser's name, the host's key terms added, a part without speech-like sound answered
//! without a call, each heard part's digests kept, a Sankshep part's Ogg file offered to the
//! recogniser and forwarded, and heard sound kept for the host. With speakers on (`[kantha]`),
//! the recogniser's own speaker turns of each part are kept for them, and the part's sound goes
//! to the Kantha sidecar's queue (or nowhere, when it is full) before it is heard.

use std::sync::Arc;
use std::time::Instant;

use shruti_hear::{Compressed, Diarized, HearFailure, Heard, HeardTimed, Recognise, Request};
use shruti_server::DictationId;

use super::{quiet, silent_answer};
use crate::metrics::Metrics;

/// A dictation's recogniser whose every hearing is counted and timed, by its name only.
pub(super) struct Metered {
    pub(super) name: String,
    /// The dictation it hears for, when known: the reason of a failure is kept for the
    /// engine's fault under it.
    pub(super) dictation: Option<DictationId>,
    pub(super) inner: Box<dyn Recognise + Send>,
    pub(super) metrics: Arc<Metrics>,
    /// The spool, dictation and sink that keep each heard part's sound for the host.
    pub(super) tee: Option<(
        Arc<crate::forward::Spool>,
        DictationId,
        crate::forward::ForwardPlan,
    )>,
    /// The host's vocabulary hook and the dictation, for its key terms.
    pub(super) vocabulary: Option<(Arc<crate::hooks::HttpHooks>, DictationId)>,
    /// The marks and the dictation that keep each heard part's digest (`soundSha256`).
    pub(super) sound: Option<(Arc<crate::marks::Marks>, DictationId)>,
    /// Sankshep and the dictation, for each heard part's packets.
    pub(super) compressed: Option<(Arc<crate::sankshep::Sankshep>, DictationId)>,
    /// Whether a part without speech-like sound is answered empty without a call.
    pub(super) skip_silent: bool,
    /// The speakers' ears and the dictation, when speakers are on.
    pub(super) speakers: Option<(Arc<crate::speakers::Ears>, DictationId)>,
}

impl Metered {
    /// Counts one hearing; a failure is counted and logged by its reason as well.
    fn count<T>(&self, heard: &Result<T, HearFailure>, began: Instant) {
        let outcome = match heard {
            Ok(_) => "answered",
            Err(failure) => {
                self.metrics.recogniser_failed(&self.name, *failure);
                crate::metrics::outcome_of(*failure)
            }
        };
        self.metrics.heard(&self.name, outcome, began.elapsed());
    }
}

impl Metered {
    /// The request's word list with the dictation's key terms from the host added (empty when
    /// there are none to add).
    fn with_terms(&self, request: &Request<'_>) -> Vec<String> {
        let Some((hooks, dictation)) = &self.vocabulary else {
            return Vec::new();
        };
        let trace = self.metrics.nadi().traceparent(dictation.as_str());
        let extra = hooks.vocabulary_traced(dictation.as_str(), trace.as_deref());
        if extra.is_empty() {
            return Vec::new();
        }
        request
            .words
            .iter()
            .chain(extra.iter().filter(|word| !request.words.contains(word)))
            .take(crate::hooks::VOCABULARY_WORDS_MAX)
            .cloned()
            .collect()
    }
}

impl Recognise for Metered {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        let began = Instant::now();
        let heard = self.inner.hear(request);
        self.count(&heard, began);
        heard
    }

    fn hear_keyed(&mut self, request: &Request<'_>, key: u64) -> Result<HeardTimed, HearFailure> {
        let began = Instant::now();
        let kept = self.note_heard(request);
        let ogg = kept.as_ref().map(|kept| kept.ogg());
        let request = match &ogg {
            Some(bytes) => request.with_compressed(Compressed::ogg_opus(bytes)),
            None => *request,
        };
        let heard = self.hear_now(&request, key, began);
        self.forward(&request, kept.as_deref(), ogg.as_deref());
        heard
    }
}

impl Metered {
    /// Keeps the digest of the part's samples, and for a Sankshep part whose decoded samples
    /// are this clip, the digest of its packets; those packets.
    fn note_heard(&self, request: &Request<'_>) -> Option<Arc<crate::sankshep::Kept>> {
        let ((marks, dictation), part) = self.sound.as_ref().zip(request.part)?;
        let digest = crate::marks::sound_sha256(request.sound);
        let kept = self.compressed.as_ref().and_then(|(sankshep, dictation)| {
            let kept = sankshep.store().get(dictation.as_str(), part.0)?;
            (kept.sound_sha256 == digest).then_some(kept)
        });
        marks.heard(dictation.as_str(), part.0, digest);
        if let Some(kept) = &kept {
            let digest = kept.compressed_sha256.clone();
            marks.compressed(dictation.as_str(), part.0, digest);
        }
        kept
    }

    /// Hears the clip, or answers a part without speech-like sound empty without a call.
    fn hear_now(
        &mut self,
        request: &Request<'_>,
        key: u64,
        began: Instant,
    ) -> Result<HeardTimed, HearFailure> {
        if self.skip_silent && quiet(request.sound) {
            // A part without speech-like sound is not sent to the recogniser at all: it costs a
            // paid call and can only come back empty or invented. It is answered empty here, so
            // the core ends it as silence, or as not understood when the client heard a voice.
            self.metrics
                .heard(&self.name, "silentSkipped", began.elapsed());
            return Ok(silent_answer());
        }
        self.tap_sound(request);
        let merged = self.with_terms(request);
        let mut with_terms = *request;
        if !request.voiced || quiet(request.sound) {
            // A word list on a near-silent clip is how a recogniser comes to "hear" its terms
            // in the silence: a part the client heard no voice in, or a quiet part, is heard
            // with none, neither the profile's nor the host's key terms.
            with_terms.words = &[];
        } else if !merged.is_empty() {
            with_terms.words = &merged;
        }
        let heard = self.inner.hear_diarized(&with_terms, key);
        self.count(&heard, began);
        if let Err(failure) = &heard {
            self.metrics
                .hearing_failed(self.dictation.as_ref(), &self.name, *failure);
        }
        heard.map(|diarized| self.keep_turns(request, diarized))
    }

    /// Gives a voiced part's sound to the speakers' sidecar, when there is one.
    fn tap_sound(&self, request: &Request<'_>) {
        let Some(((ears, dictation), part)) = self.speakers.as_ref().zip(request.part) else {
            return;
        };
        if request.voiced && ears.wants_sound() {
            ears.sound(
                (dictation.as_str(), part.0),
                request.sound,
                request.sample_rate.0,
            );
        }
    }

    /// Keeps the recogniser's speaker turns of the part for the speakers; the words go on.
    fn keep_turns(&self, request: &Request<'_>, diarized: Diarized) -> HeardTimed {
        if let Some(((ears, dictation), part)) = self.speakers.as_ref().zip(request.part) {
            ears.keep((dictation.as_str(), part.0), &self.name, diarized.turns);
        }
        diarized.timed
    }

    /// Keeps the part's sound for its host when the profile forwards it: a Sankshep part's
    /// Ogg file as the client's packets made it, any other part as WAV.
    fn forward(
        &self,
        request: &Request<'_>,
        kept: Option<&crate::sankshep::Kept>,
        ogg: Option<&[u8]>,
    ) {
        let Some(((spool, dictation, plan), part)) = self.tee.as_ref().zip(request.part) else {
            return;
        };
        let trace = self.metrics.nadi().traceparent(dictation.as_str());
        match kept.zip(ogg) {
            Some((kept, ogg)) => {
                spool.keep_compressed((dictation, part.0), (kept, ogg), (plan, trace))
            }
            None => spool.keep_traced(
                (dictation, part.0),
                (request.sound, request.sample_rate.0),
                (plan, trace),
            ),
        }
    }
}
