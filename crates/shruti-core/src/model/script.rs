//! Writing systems, to tell an answer in a foreign script from one in the language's own.

use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};

/// A writing system. Letters outside every listed script count as `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Script {
    /// Latin letters, with their accented forms.
    Latin,
    /// Bengali and Assamese.
    Bengali,
    /// Devanagari.
    Devanagari,
    /// Arabic.
    Arabic,
    /// Cyrillic.
    Cyrillic,
    /// Greek.
    Greek,
    /// Han characters.
    Han,
    /// Any other letter.
    Other,
}

/// Code point ranges of the scripts, lowest first. A table, not logic, so it can grow.
const RANGES: [(u32, u32, Script); 9] = [
    (0x0041, 0x024F, Script::Latin),
    (0x0370, 0x03FF, Script::Greek),
    (0x0400, 0x04FF, Script::Cyrillic),
    (0x0600, 0x06FF, Script::Arabic),
    (0x0900, 0x097F, Script::Devanagari),
    (0x0980, 0x09FF, Script::Bengali),
    (0x1E00, 0x1EFF, Script::Latin),
    (0x4E00, 0x9FFF, Script::Han),
    (0xFB50, 0xFDFF, Script::Arabic),
];

/// Code point ranges of marks that combine with the letter before them (Unicode categories Mn
/// and Mc) in the listed scripts and the general combining blocks. A table, not logic.
const MARKS: [(u32, u32); 17] = [
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x0670, 0x0670),
    (0x06D6, 0x06ED),
    (0x0900, 0x0903),
    (0x093A, 0x094F),
    (0x0951, 0x0957),
    (0x0962, 0x0963),
    (0x0981, 0x0983),
    (0x09BC, 0x09D7),
    (0x09E2, 0x09E3),
    (0x09FE, 0x09FE),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x20D0, 0x20FF),
];

/// True when the character is a mark that combines with the letter before it.
#[must_use]
pub fn is_mark(letter: char) -> bool {
    let code = u32::from(letter);
    MARKS
        .iter()
        .any(|(low, high)| code >= *low && code <= *high)
}

impl Script {
    /// The script of a letter; `None` for anything that is not a letter.
    #[must_use]
    pub fn of(letter: char) -> Option<Script> {
        if !letter.is_alphabetic() {
            return None;
        }
        let code = u32::from(letter);
        let found = RANGES
            .iter()
            .find(|(low, high, _)| code >= *low && code <= *high);
        Some(found.map_or(Script::Other, |(_, _, script)| *script))
    }

    /// The tag of this script in the encoding.
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Script::Latin => 1,
            Script::Bengali => 2,
            Script::Devanagari => 3,
            Script::Arabic => 4,
            Script::Cyrillic => 5,
            Script::Greek => 6,
            Script::Han => 7,
            Script::Other => 8,
        }
    }
}

impl Encode for Script {
    fn encode(&self, out: &mut Encoder) {
        out.tag(self.tag());
    }
}

impl Decode for Script {
    fn decode(input: &mut Decoder<'_>) -> Result<Script, DecodeError> {
        let at = input.position();
        let tag = input.tag()?;
        SCRIPTS
            .into_iter()
            .find(|script| script.tag() == tag)
            .ok_or(DecodeError::BadTag { at })
    }
}

/// Every script, so that a tag can be read back.
const SCRIPTS: [Script; 8] = [
    Script::Latin,
    Script::Bengali,
    Script::Devanagari,
    Script::Arabic,
    Script::Cyrillic,
    Script::Greek,
    Script::Han,
    Script::Other,
];

#[cfg(test)]
mod tests {
    use super::Script;

    // covers: REQ-DOUBT-003
    #[test]
    fn letters_are_told_apart() {
        assert_eq!(Script::of('a'), Some(Script::Latin));
        assert_eq!(Script::of('হ'), Some(Script::Bengali));
        assert_eq!(Script::of('5'), None);
        assert_eq!(Script::of('ა'), Some(Script::Other));
    }
}
