//! What can be wrong with settings or a layout. The check reports every problem at once.

/// One problem found by the settings check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsProblem {
    /// A number lies outside its allowed range (see `defaults`).
    OutOfRange {
        /// The setting's name.
        name: &'static str,
        /// The value given.
        value: u64,
    },
    /// Two limits do not fit together.
    Inconsistent {
        /// The rule they break.
        rule: &'static str,
    },
    /// A list holds more entries than allowed.
    TooMany {
        /// What the list holds.
        what: &'static str,
        /// The most it may hold.
        max: u64,
    },
    /// A name or id is empty or longer than allowed.
    BadName {
        /// What kind of name.
        what: &'static str,
    },
    /// A name or id occurs twice. The name itself is not repeated, it may be private.
    Duplicate {
        /// What kind of name.
        what: &'static str,
        /// The position of the second one.
        position: u32,
    },
    /// A reference to something the settings do not hold.
    Unknown {
        /// What kind of thing.
        what: &'static str,
        /// The position of the reference.
        position: u32,
    },
    /// Something that must be there is missing.
    Missing {
        /// What is missing.
        what: &'static str,
    },
    /// Fields are nested deeper than a group holding fields.
    TooDeep {
        /// The position of the field, in the order walked.
        position: u32,
    },
}
