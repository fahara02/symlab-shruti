//! Every default and every allowed range, in one place. Each limit has its unit in its name, a
//! reason, and the range the settings check holds it to. Nothing in the logic names a number.

/// A default with the range it may be set within.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    /// The name of the setting, as problems report it.
    pub name: &'static str,
    /// The value when the host sets none.
    pub default: u64,
    /// The smallest allowed value.
    pub min: u64,
    /// The largest allowed value.
    pub max: u64,
}

impl Bound {
    /// True when `value` lies within the range.
    #[must_use]
    pub const fn allows(&self, value: u64) -> bool {
        value >= self.min && value <= self.max
    }
}

/// Samples per second. 16 kHz is what speech recognisers expect; 8 to 48 kHz are the rates of
/// telephones and microphones.
pub const SAMPLE_RATE_HZ: Bound = Bound {
    name: "sample_rate_hz",
    default: 16_000,
    min: 8_000,
    max: 48_000,
};

/// Sound one dictation may hold that is not yet heard. 60 s is 1.9 MB at 16 kHz, enough for
/// several parts waiting on a slow recogniser; above it a frame is refused, not queued.
pub const KEPT_SOUND_MS_MAX: Bound = Bound {
    name: "kept_sound_ms_max",
    default: 60_000,
    min: 1_000,
    max: 600_000,
};

/// The longest part. Recognisers take up to about 30 s; the client cuts long before.
pub const PART_MS_MAX: Bound = Bound {
    name: "part_ms_max",
    default: 30_000,
    min: 500,
    max: 120_000,
};

/// Time for all hearings of one part, from the moment it can be heard. 20 s leaves the local
/// fallback room after a cloud recogniser gave up.
pub const PART_BUDGET_MS: Bound = Bound {
    name: "part_budget_ms",
    default: 20_000,
    min: 500,
    max: 120_000,
};

/// Time one recogniser has to answer, when its settings name none.
pub const ANSWER_BUDGET_MS: Bound = Bound {
    name: "answer_budget_ms",
    default: 6_000,
    min: 100,
    max: 120_000,
};

/// The shortest part a recogniser is sent, when its settings name one; 0 means none. A part
/// shorter than every recogniser's shortest is not heard by any. Up to 10 s.
pub const SHORTEST_MS: Bound = Bound {
    name: "shortest_ms",
    default: 0,
    min: 0,
    max: 10_000,
};

/// How long missing frames or a missing part are waited for before the gap is reported.
pub const PART_WAIT_MS: Bound = Bound {
    name: "part_wait_ms",
    default: 1_500,
    min: 0,
    max: 60_000,
};

/// Sound before the first live words are read.
pub const LIVE_FIRST_MS: Bound = Bound {
    name: "live_first_ms",
    default: 1_200,
    min: 100,
    max: 30_000,
};

/// New sound between two readings of live words.
pub const LIVE_EVERY_MS: Bound = Bound {
    name: "live_every_ms",
    default: 600,
    min: 100,
    max: 30_000,
};

/// Time a reading of live words may take.
pub const LIVE_BUDGET_MS: Bound = Bound {
    name: "live_budget_ms",
    default: 3_000,
    min: 100,
    max: 30_000,
};

/// Time a placement may take.
pub const PLACE_BUDGET_MS: Bound = Bound {
    name: "place_budget_ms",
    default: 12_000,
    min: 100,
    max: 120_000,
};

/// Parts known and not yet committed. More are refused until earlier ones are done.
pub const OPEN_PARTS_MAX: Bound = Bound {
    name: "open_parts_max",
    default: 16,
    min: 1,
    max: 256,
};

/// Hearings of one dictation at the same time.
pub const PARALLEL_HEARINGS_MAX: Bound = Bound {
    name: "parallel_hearings_max",
    default: 6,
    min: 1,
    max: 32,
};

/// Parts in one dictation.
pub const PARTS_MAX: Bound = Bound {
    name: "parts_max",
    default: 2_000,
    min: 1,
    max: 100_000,
};

/// Code points in one answer. Longer answers are refused as hostile.
pub const ANSWER_CHARS_MAX: Bound = Bound {
    name: "answer_chars_max",
    default: 2_000,
    min: 16,
    max: 100_000,
};

/// Words per second of sound above which an answer is taken as broken. Fast dictation stays well
/// below 6; the default leaves room for languages with short words, because an answer refused
/// for this is a phrase lost when every recogniser hears it alike.
pub const WORDS_PER_SECOND_MAX: Bound = Bound {
    name: "words_per_second_max",
    default: 10,
    min: 1,
    max: 100,
};

/// Words allowed above the rate, so that a short part may hold a few quick words.
pub const WORDS_EXTRA_MAX: Bound = Bound {
    name: "words_extra_max",
    default: 4,
    min: 0,
    max: 100,
};

/// Times one run of words may follow itself in an answer. Recognisers that loop write the same
/// words again and again; people rarely say one thing more than four times in a row.
pub const REPEATS_MAX: Bound = Bound {
    name: "repeats_max",
    default: 4,
    min: 2,
    max: 100,
};

/// Words in one part, whatever its length; bounds every comparison of two hearings.
pub const PART_WORDS_MAX: Bound = Bound {
    name: "part_words_max",
    default: 400,
    min: 1,
    max: 4_000,
};

/// Items placed at once.
pub const ITEMS_MAX: Bound = Bound {
    name: "items_max",
    default: 4_000,
    min: 1,
    max: 100_000,
};

/// Spans in one item.
pub const ITEM_SPANS_MAX: Bound = Bound {
    name: "item_spans_max",
    default: 64,
    min: 1,
    max: 4_096,
};

/// Questions in one dictation.
pub const QUESTIONS_MAX: Bound = Bound {
    name: "questions_max",
    default: 256,
    min: 0,
    max: 10_000,
};

/// Fields in a layout, groups and their fields included.
pub const FIELDS_MAX: Bound = Bound {
    name: "fields_max",
    default: 512,
    min: 1,
    max: 10_000,
};

/// Nesting of fields: a group holds fields, and holds no groups.
pub const FIELD_DEPTH_MAX: u32 = 2;

/// Code points in an id or a name given by the host.
pub const NAME_CHARS_MAX: Bound = Bound {
    name: "name_chars_max",
    default: 128,
    min: 1,
    max: 1_024,
};

/// Events in one dictation. With the parts limit this bounds the journal.
pub const EVENTS_MAX: Bound = Bound {
    name: "events_max",
    default: 100_000,
    min: 16,
    max: 10_000_000,
};

/// Words in one language's word list. Some cloud recognisers bill more above 100.
pub const WORD_LIST_MAX: Bound = Bound {
    name: "word_list_max",
    default: 100,
    min: 0,
    max: 1_000,
};

/// Phrases, counted back from the last, in which "change <a> to <b>" looks for the words `a`.
/// A person correcting by voice means what they just said; reaching further back would let a
/// common word be changed in a phrase they no longer see.
pub const CORRECTION_REACH_PHRASES: Bound = Bound {
    name: "correction_reach_phrases",
    default: 5,
    min: 1,
    max: 50,
};

/// The silence in a phrase's word times before a command that makes it a command at the end of
/// the phrase ("left window cracked ... scratch that"). Words of one breath stand closer than
/// 300 ms; a pause a client cuts a part at is longer (often 600 ms and more).
pub const COMMAND_PAUSE_MS: Bound = Bound {
    name: "command_pause_ms",
    default: 300,
    min: 100,
    max: 2_000,
};

/// Share of letters from scripts the language does not allow, above which an answer is refused.
pub const FOREIGN_SHARE_PERMILLE: Bound = Bound {
    name: "foreign_share_permille",
    default: 300,
    min: 0,
    max: 1_000,
};

/// How far a phrase said alone may be from a field's spoken name and still be asked about as that
/// heading misheard: edits of letters per thousand letters of the longer of the two. 300 is
/// measured: misheard headings ("sommery" for "summary", "note" for "notes") lie at 285 or
/// below, ordinary short answers ("no", "none", "sorry", "left") at 400 or above; see the
/// table in `recognition/heading.rs`. 0: never asked. Above 500, half the letters could differ.
pub const NEAR_HEADING_PERMILLE: Bound = Bound {
    name: "near_heading_permille",
    default: 300,
    min: 0,
    max: 500,
};

/// What the spoken command "new line" writes in an item's text.
pub const NEW_LINE_WRITTEN: &str = "\n";

/// What the spoken command "new paragraph" writes in an item's text.
pub const NEW_PARAGRAPH_WRITTEN: &str = "\n\n";

/// What the spoken command "full stop" writes in an item's text, joined to the word before.
pub const FULL_STOP_WRITTEN: &str = ".";

/// Confidence below which a phrase is shown as low. 0: never.
pub const LOW_CONFIDENCE_PERMILLE: Bound = Bound {
    name: "low_confidence_permille",
    default: 0,
    min: 0,
    max: 1_000,
};

/// Gaps remembered in one part; a part with more is not heard.
pub const PART_GAPS_MAX: Bound = Bound {
    name: "part_gaps_max",
    default: 32,
    min: 1,
    max: 1_024,
};

/// Recognisers in the settings.
pub const RECOGNISERS_MAX: Bound = Bound {
    name: "recognisers_max",
    default: 16,
    min: 1,
    max: 64,
};

/// Languages in the settings.
pub const LANGUAGES_MAX: Bound = Bound {
    name: "languages_max",
    default: 32,
    min: 1,
    max: 256,
};

/// Length of one block of the sound store. Smaller blocks waste less room, larger ones cost
/// less bookkeeping; 100 ms is 1600 samples at 16 kHz.
pub const SOUND_BLOCK_MS: Bound = Bound {
    name: "sound_block_ms",
    default: 100,
    min: 10,
    max: 1_000,
};
