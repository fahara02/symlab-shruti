//! Dictation ids: who knows the id can ask to attach, so a hub's ids come from an injected source
//! that nobody can guess ([`RandomIds`]); tests use [`CountingIds`], which is the same every run.
//! An id from outside is checked before use: it also names a journal, so it holds only letters,
//! digits, `-` and `_`, and never a path.

use std::fmt;

/// The most characters of an id.
pub const ID_CHARS_MAX: usize = 64;

/// The id of one dictation in a hub.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DictationId(String);

impl DictationId {
    /// Checks an id from outside: 1 to [`ID_CHARS_MAX`] ASCII letters, digits, `-` or `_`.
    ///
    /// ```
    /// use shruti_server::DictationId;
    /// assert!(DictationId::parse("a1-b_2").is_some());
    /// assert!(DictationId::parse("../journal").is_none());
    /// assert!(DictationId::parse("").is_none());
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Option<DictationId> {
        let allowed = |character: char| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        };
        let fits = !text.is_empty() && text.len() <= ID_CHARS_MAX && text.chars().all(allowed);
        fits.then(|| DictationId(text.to_owned()))
    }

    /// The id as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Characters of an id its `Debug` form shows: enough to tell ids apart in a log, too few to
/// attach with.
const DEBUG_PREFIX_CHARS: usize = 4;

impl fmt::Debug for DictationId {
    /// Who knows the id may ask to attach, so only a short prefix is shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix: String = self.0.chars().take(DEBUG_PREFIX_CHARS).collect();
        write!(formatter, "DictationId({prefix}\u{2026})")
    }
}

impl fmt::Display for DictationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Where new ids come from.
///
/// # Contract
///
/// Every id it gives passes [`DictationId::parse`]. For a hub that clients reach over a network,
/// ids cannot be guessed from earlier ones. `None` when no id can be made now; the hub then
/// refuses to open a dictation. It never panics.
pub trait IdSource: Send {
    /// A new id.
    fn next_id(&mut self) -> Option<DictationId>;
}

/// Ids `<prefix>-1`, `<prefix>-2` …: the same every run, for tests. They can be guessed.
#[derive(Clone, Debug)]
pub struct CountingIds {
    prefix: String,
    next: u64,
}

impl CountingIds {
    /// Counts from 1 after this prefix (letters, digits, `-` or `_`).
    #[must_use]
    pub fn new(prefix: &str) -> CountingIds {
        CountingIds {
            prefix: prefix.to_owned(),
            next: 1,
        }
    }
}

impl IdSource for CountingIds {
    fn next_id(&mut self) -> Option<DictationId> {
        let id = DictationId::parse(&format!("{}-{}", self.prefix, self.next))?;
        self.next = self.next.checked_add(1)?;
        Some(id)
    }
}

/// Bytes of randomness in one id: 128 bits, as many as a random UUID.
#[cfg(feature = "random-ids")]
const RANDOM_ID_BYTES: usize = 16;

/// Ids of 128 random bits from the operating system, as 32 hexadecimal digits.
#[cfg(feature = "random-ids")]
#[derive(Clone, Copy, Debug, Default)]
pub struct RandomIds;

#[cfg(feature = "random-ids")]
impl IdSource for RandomIds {
    fn next_id(&mut self) -> Option<DictationId> {
        let mut bytes = [0_u8; RANDOM_ID_BYTES];
        getrandom::fill(&mut bytes).ok()?;
        let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        DictationId::parse(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVER-013
    #[test]
    fn ids_from_outside_are_checked() {
        assert!(DictationId::parse("abc-DEF_09").is_some());
        for bad in [
            "",
            "a/b",
            "a\\b",
            "..",
            "a b",
            "é",
            &"x".repeat(ID_CHARS_MAX + 1),
        ] {
            assert_eq!(DictationId::parse(bad), None, "{bad:?}");
        }
    }

    // covers: REQ-SERVER-026
    #[test]
    fn debug_shows_only_a_short_prefix() {
        let id = DictationId::parse("0123456789abcdef").unwrap();
        let shown = format!("{id:?}");
        assert_eq!(shown, "DictationId(0123\u{2026})");
        assert!(!shown.contains("4567"));
    }

    // covers: REQ-SERVER-013
    #[test]
    fn counting_ids_are_the_same_every_run() {
        let mut ids = CountingIds::new("test");
        assert_eq!(ids.next_id().unwrap().as_str(), "test-1");
        assert_eq!(ids.next_id().unwrap().as_str(), "test-2");
    }

    // covers: REQ-SERVER-013
    #[cfg(feature = "random-ids")]
    #[test]
    fn random_ids_are_long_and_differ() {
        let mut ids = RandomIds;
        let first = ids.next_id().unwrap();
        let second = ids.next_id().unwrap();
        assert_eq!(first.as_str().len(), 32);
        assert_ne!(first, second);
    }
}
