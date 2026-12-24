//! Spoken text: what a recogniser heard or a person typed. It is private, so its `Debug` shows
//! only its length; it never reaches a log or an error text by accident (guarantee 12).

use std::fmt;

/// Text that was heard or typed. Compare and read it; printing it with `{:?}` shows its length.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spoken(String);

impl Spoken {
    /// Wraps text.
    #[must_use]
    pub fn new(text: String) -> Spoken {
        Spoken(text)
    }

    /// The text itself, for the host to show or send on.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The number of Unicode code points.
    #[must_use]
    pub fn char_count(&self) -> u64 {
        u64::try_from(self.0.chars().count()).unwrap_or(u64::MAX)
    }

    /// True when it holds no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Spoken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Spoken({} chars)", self.char_count())
    }
}

#[cfg(test)]
mod tests {
    use super::Spoken;

    // covers: REQ-PRIV-001
    #[test]
    fn debug_shows_the_length_only() {
        let text = Spoken::new("left engine".to_owned());
        assert_eq!(format!("{text:?}"), "Spoken(11 chars)");
    }
}
