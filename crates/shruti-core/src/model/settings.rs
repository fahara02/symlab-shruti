//! Settings of one dictation. A dictation can only be made from `Settings`, and `Settings` can
//! only be made by `Settings::check`, which reports every problem of a `SettingsDraft` at once.

use std::collections::BTreeSet;

use crate::base::units::{Permille, RecogniserNo, SampleRate};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::defaults::{
    LANGUAGES_MAX, LOW_CONFIDENCE_PERMILLE, RECOGNISERS_MAX, SAMPLE_RATE_HZ,
};
use crate::model::language::{Language, LanguageDraft};
use crate::model::layout::{FieldDraft, Layout, LayoutDraft};
use crate::model::limits::{Limits, LimitsDraft};
use crate::model::problem::SettingsProblem;
use crate::model::recogniser::{Recogniser, RecogniserDraft};

/// Settings as the host writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsDraft {
    /// Samples per second; the sound is mono 16-bit PCM.
    pub sample_rate_hz: u64,
    /// The client keeps its sound and sends missing ranges again when asked.
    pub keeps_sound: bool,
    /// The code of the language the dictation starts in.
    pub language: String,
    /// The languages, each with its scripts, word list and decisive words.
    pub languages: Vec<LanguageDraft>,
    /// Recognisers in order of preference.
    pub recognisers: Vec<RecogniserDraft>,
    /// The fields words can be placed in.
    pub layout: LayoutDraft,
    /// Limits.
    pub limits: LimitsDraft,
    /// Each part is heard a second time by another recogniser.
    pub second_hearing: bool,
    /// Live words are read while a part is spoken.
    pub live_words: bool,
    /// Placements are asked for after phrases and changes.
    pub placement: bool,
    /// Confidence below which a phrase is low, in thousandths.
    pub low_confidence_permille: u64,
    /// When two hearings differ in a decisive word and a third recogniser serves the language,
    /// it is asked too, within the part's budget, before the phrase is written; its question
    /// then names the option two of the three hearings agree on. The person still decides.
    pub third_hearing: bool,
    /// An answer refused for its script, whose letters fit another language of the settings, has
    /// the part heard again in that language, once per part.
    pub switch_language_by_script: bool,
}

impl Default for SettingsDraft {
    fn default() -> SettingsDraft {
        SettingsDraft {
            sample_rate_hz: SAMPLE_RATE_HZ.default,
            keeps_sound: false,
            language: String::new(),
            languages: Vec::new(),
            recognisers: Vec::new(),
            layout: LayoutDraft::default(),
            limits: LimitsDraft::default(),
            second_hearing: false,
            live_words: true,
            placement: true,
            low_confidence_permille: LOW_CONFIDENCE_PERMILLE.default,
            third_hearing: false,
            switch_language_by_script: false,
        }
    }
}

/// Checked settings, frozen for the dictation they start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    sample_rate: SampleRate,
    keeps_sound: bool,
    language: String,
    languages: Vec<Language>,
    recognisers: Vec<Recogniser>,
    layout: Layout,
    limits: Limits,
    second_hearing: bool,
    live_words: bool,
    placement: bool,
    low_confidence: Permille,
    third_hearing: bool,
    switch_language_by_script: bool,
}

impl Settings {
    /// Checks a draft. Returns every problem found, or the checked settings.
    ///
    /// ```
    /// use shruti_core::{Script, Settings, SettingsDraft, LanguageDraft, RecogniserDraft};
    /// let mut draft = SettingsDraft::default();
    /// draft.language = "en".to_owned();
    /// draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
    /// draft.recognisers.push(RecogniserDraft::new("cloud"));
    /// assert!(Settings::check(&draft).is_ok());
    /// ```
    pub fn check(draft: &SettingsDraft) -> Result<Settings, Vec<SettingsProblem>> {
        let mut problems = Vec::new();
        check_counts(
            draft.languages.len(),
            draft.recognisers.len(),
            &mut problems,
        );
        let settings = Settings {
            sample_rate: sample_rate(draft.sample_rate_hz, &mut problems),
            keeps_sound: draft.keeps_sound,
            language: draft.language.clone(),
            languages: draft
                .languages
                .iter()
                .map(|l| Language::check(l, &mut problems))
                .collect(),
            recognisers: draft
                .recognisers
                .iter()
                .map(|r| Recogniser::check(r, &mut problems))
                .collect(),
            layout: Layout::check(&draft.layout, &mut problems),
            limits: Limits::check(&draft.limits, &mut problems),
            second_hearing: draft.second_hearing,
            live_words: draft.live_words,
            placement: draft.placement,
            low_confidence: low_confidence(draft.low_confidence_permille, &mut problems),
            third_hearing: draft.third_hearing,
            switch_language_by_script: draft.switch_language_by_script,
        };
        settings.check_references(&mut problems);
        if problems.is_empty() {
            Ok(settings)
        } else {
            Err(problems)
        }
    }

    /// The same settings with one more field, or a group with its fields, at the end of the
    /// layout. The new layout is checked as `check` checks a layout, with the fields already
    /// there, and its spoken names against the languages; every problem is returned at once and
    /// these settings stay as they are. Fields already there keep their ids and shapes.
    ///
    /// ```
    /// use shruti_core::{FieldDraft, LanguageDraft, RecogniserDraft, Script};
    /// use shruti_core::{Settings, SettingsDraft};
    /// let mut draft = SettingsDraft::default();
    /// draft.language = "en".to_owned();
    /// draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
    /// draft.recognisers.push(RecogniserDraft::new("cloud"));
    /// draft.layout.fields.push(FieldDraft::plain("notes"));
    /// let settings = Settings::check(&draft).expect("valid settings");
    /// let wider = settings.with_field(&FieldDraft::plain("extra")).expect("a new field");
    /// assert_eq!(wider.layout().len(), 2);
    /// assert!(settings.with_field(&FieldDraft::plain("notes")).is_err());
    /// ```
    pub fn with_field(&self, field: &FieldDraft) -> Result<Settings, Vec<SettingsProblem>> {
        let mut problems = Vec::new();
        let Some(mut draft) = self.layout.draft() else {
            let rule = "a layout is the one its fields check to";
            return Err(vec![SettingsProblem::Inconsistent { rule }]);
        };
        draft.fields.push(field.clone());
        let settings = Settings {
            layout: Layout::check(&draft, &mut problems),
            ..self.clone()
        };
        settings.check_references(&mut problems);
        if problems.is_empty() {
            Ok(settings)
        } else {
            Err(problems)
        }
    }

    /// Checks that names are unique and that every code named is a language of the settings.
    fn check_references(&self, problems: &mut Vec<SettingsProblem>) {
        let mut codes = BTreeSet::new();
        for (position, language) in (0_u32..).zip(&self.languages) {
            if !codes.insert(language.code()) {
                problems.push(SettingsProblem::Duplicate {
                    what: "language code",
                    position,
                });
            }
        }
        if !codes.contains(self.language.as_str()) {
            problems.push(SettingsProblem::Unknown {
                what: "starting language",
                position: 0,
            });
        }
        let unknown_names = self.layout.name_languages();
        if unknown_names.iter().any(|code| !codes.contains(code)) {
            let what = "language of a field's spoken name";
            problems.push(SettingsProblem::Unknown { what, position: 0 });
        }
        let mut names = BTreeSet::new();
        for (position, recogniser) in (0_u32..).zip(&self.recognisers) {
            if !names.insert(recogniser.name()) {
                problems.push(SettingsProblem::Duplicate {
                    what: "recogniser name",
                    position,
                });
            }
            if recogniser
                .language_codes()
                .iter()
                .any(|code| !codes.contains(code.as_str()))
            {
                problems.push(SettingsProblem::Unknown {
                    what: "language of a recogniser",
                    position,
                });
            }
        }
    }

    /// Samples per second.
    #[must_use]
    pub fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    /// True when the client sends missing sound again when asked.
    #[must_use]
    pub fn keeps_sound(&self) -> bool {
        self.keeps_sound
    }

    /// The code of the starting language.
    #[must_use]
    pub fn starting_language(&self) -> &str {
        &self.language
    }

    /// The language with this code.
    #[must_use]
    pub fn language(&self, code: &str) -> Option<&Language> {
        self.languages
            .iter()
            .find(|language| language.code() == code)
    }

    /// The recogniser at this place in the order.
    #[must_use]
    pub fn recogniser(&self, number: RecogniserNo) -> Option<&Recogniser> {
        self.recognisers.get(usize::from(number.0))
    }

    /// The recognisers serving a language, in order of preference.
    #[must_use]
    pub fn recognisers_for(&self, code: &str) -> Vec<RecogniserNo> {
        (0_u16..)
            .zip(&self.recognisers)
            .filter(|(_, recogniser)| recogniser.serves(code))
            .map(|(number, _)| RecogniserNo(number))
            .collect()
    }

    /// The layout.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The limits.
    #[must_use]
    pub fn limits(&self) -> &LimitsDraft {
        self.limits.values()
    }

    /// True when each part is heard twice.
    #[must_use]
    pub fn second_hearing(&self) -> bool {
        self.second_hearing
    }

    /// True when live words are read.
    #[must_use]
    pub fn live_words(&self) -> bool {
        self.live_words
    }

    /// True when placements are asked for.
    #[must_use]
    pub fn placement(&self) -> bool {
        self.placement
    }

    /// Confidence below which a phrase is low.
    #[must_use]
    pub fn low_confidence(&self) -> Permille {
        self.low_confidence
    }

    /// True when a third recogniser is asked about a decisive difference of two hearings.
    #[must_use]
    pub fn third_hearing(&self) -> bool {
        self.third_hearing
    }

    /// True when an answer in another language's script has its part heard in that language.
    #[must_use]
    pub fn switch_language_by_script(&self) -> bool {
        self.switch_language_by_script
    }

    /// The languages, in the order of the settings.
    #[must_use]
    pub fn languages(&self) -> &[Language] {
        &self.languages
    }
}

/// Checks the lengths of the lists.
fn check_counts(languages: usize, recognisers: usize, problems: &mut Vec<SettingsProblem>) {
    let empty = recognisers == 0;
    let languages = u64::try_from(languages).unwrap_or(u64::MAX);
    if languages > LANGUAGES_MAX.default {
        problems.push(SettingsProblem::TooMany {
            what: "languages",
            max: LANGUAGES_MAX.default,
        });
    }
    let recognisers = u64::try_from(recognisers).unwrap_or(u64::MAX);
    if recognisers > RECOGNISERS_MAX.default {
        problems.push(SettingsProblem::TooMany {
            what: "recognisers",
            max: RECOGNISERS_MAX.default,
        });
    }
    if empty {
        problems.push(SettingsProblem::Missing {
            what: "a recogniser",
        });
    }
}

/// The checked sample rate.
fn sample_rate(value: u64, problems: &mut Vec<SettingsProblem>) -> SampleRate {
    if !SAMPLE_RATE_HZ.allows(value) {
        problems.push(SettingsProblem::OutOfRange {
            name: SAMPLE_RATE_HZ.name,
            value,
        });
    }
    SampleRate(u32::try_from(value).unwrap_or(0))
}

/// The checked confidence threshold.
fn low_confidence(value: u64, problems: &mut Vec<SettingsProblem>) -> Permille {
    let checked = u16::try_from(value).ok().and_then(Permille::new);
    if checked.is_none() {
        let name = LOW_CONFIDENCE_PERMILLE.name;
        problems.push(SettingsProblem::OutOfRange { name, value });
    }
    checked.unwrap_or_default()
}

impl Encode for Settings {
    fn encode(&self, out: &mut Encoder) {
        self.sample_rate.encode(out);
        out.bool(self.keeps_sound);
        out.text(&self.language);
        out.list(&self.languages);
        out.list(&self.recognisers);
        self.layout.encode(out);
        self.limits.encode(out);
        out.bool(self.second_hearing);
        out.bool(self.live_words);
        out.bool(self.placement);
        self.low_confidence.encode(out);
        out.bool(self.third_hearing);
        out.bool(self.switch_language_by_script);
    }
}

impl Decode for Settings {
    /// Reads settings and checks them again, as `Settings::check` would: a journal may be
    /// damaged, and checked settings are the only kind there is.
    fn decode(input: &mut Decoder<'_>) -> Result<Settings, DecodeError> {
        let at = input.position();
        let settings = Settings {
            sample_rate: SampleRate::decode(input)?,
            keeps_sound: input.bool()?,
            language: input.text()?,
            languages: input.list_with(Language::decoded)?,
            recognisers: input.list_with(Recogniser::decoded)?,
            layout: Layout::decoded(input)?,
            limits: Limits::decoded(input)?,
            second_hearing: input.bool()?,
            live_words: input.bool()?,
            placement: input.bool()?,
            low_confidence: Permille::decode(input)?,
            third_hearing: input.bool()?,
            switch_language_by_script: input.bool()?,
        };
        if settings.recheck().is_empty() {
            Ok(settings)
        } else {
            Err(DecodeError::BadSettings { at })
        }
    }
}

impl Settings {
    /// Every problem the check finds in settings read back from bytes.
    fn recheck(&self) -> Vec<SettingsProblem> {
        let mut problems = Vec::new();
        check_counts(self.languages.len(), self.recognisers.len(), &mut problems);
        let rate = u64::from(self.sample_rate.0);
        let _rate = sample_rate(rate, &mut problems);
        for language in &self.languages {
            language.recheck(&mut problems);
        }
        for recogniser in &self.recognisers {
            recogniser.recheck(&mut problems);
        }
        self.layout.recheck(&mut problems);
        self.limits.recheck(&mut problems);
        self.check_references(&mut problems);
        problems
    }
}
