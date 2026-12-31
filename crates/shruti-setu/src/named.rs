//! Any `Recognise` as a provider: a name and a key-term limit put on a recogniser that has
//! neither, so the recognisers a hub already knows can stand behind the router.

use shruti_hear::{Diarized, HearFailure, Heard, HeardTimed, Recognise, Request};

use crate::provider::Provider;

/// A recogniser with a name and a key-term limit.
pub struct Named {
    name: String,
    keyterms_max: usize,
    inner: Box<dyn Recognise + Send>,
}

impl Named {
    /// `inner` known as `name`, taking at most `keyterms_max` key terms.
    #[must_use]
    pub fn new(name: &str, keyterms_max: usize, inner: Box<dyn Recognise + Send>) -> Named {
        Named {
            name: name.to_owned(),
            keyterms_max,
            inner,
        }
    }
}

impl std::fmt::Debug for Named {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Named")
            .field("name", &self.name)
            .field("keyterms_max", &self.keyterms_max)
            .finish_non_exhaustive()
    }
}

impl Recognise for Named {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.inner.hear(request)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        self.inner.hear_keyed(request, request_key)
    }

    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<Diarized, HearFailure> {
        self.inner.hear_diarized(request, request_key)
    }
}

impl Provider for Named {
    fn name(&self) -> &str {
        &self.name
    }

    fn keyterms_max(&self) -> usize {
        self.keyterms_max
    }
}
