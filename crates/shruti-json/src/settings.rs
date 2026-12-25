//! Settings as JSON: the host's draft read in (every key but `language`, `languages` and
//! `recognisers` may be left out for its default), the problems `Settings::check` finds written
//! out with a readable message each, and checked settings written out for the `started` event.

use serde_json::{Map, Value, json};
use shruti_core::{
    CommandPattern, FieldDraft, LanguageDraft, LayoutDraft, LimitsDraft, RecogniserDraft,
    RecogniserNo, Script, Settings, SettingsDraft, SettingsProblem, VoiceCommand,
};

use crate::reader::{JsonProblem, Object, elements, text};
use crate::shapes::unknown_name;

/// The keys of a settings draft.
const SETTINGS_KEYS: [&str; 13] = [
    "sampleRateHz",
    "keepsSound",
    "language",
    "languages",
    "recognisers",
    "layout",
    "limits",
    "secondHearing",
    "liveWords",
    "placement",
    "lowConfidencePermille",
    "thirdHearing",
    "switchLanguageByScript",
];

/// Reads a settings draft.
pub fn read_settings(value: &Value, path: &str) -> Result<SettingsDraft, JsonProblem> {
    let object = Object::open(value, path, &SETTINGS_KEYS)?;
    let default = SettingsDraft::default();
    let languages = object.array("languages")?.into_iter();
    let recognisers = object.array("recognisers")?.into_iter();
    Ok(SettingsDraft {
        sample_rate_hz: object.whole_or("sampleRateHz", default.sample_rate_hz)?,
        keeps_sound: object.bool_or("keepsSound", default.keeps_sound)?,
        language: object.string_or_empty("language")?,
        languages: languages
            .map(|(language, at)| read_language(language, &at))
            .collect::<Result<_, _>>()?,
        recognisers: recognisers
            .map(|(recogniser, at)| read_recogniser(recogniser, &at))
            .collect::<Result<_, _>>()?,
        layout: match object.get("layout") {
            Some(layout) => read_layout(layout, &object.path_of("layout"))?,
            None => LayoutDraft::default(),
        },
        limits: match object.get("limits") {
            Some(limits) => read_limits(limits, &object.path_of("limits"))?,
            None => LimitsDraft::default(),
        },
        second_hearing: object.bool_or("secondHearing", default.second_hearing)?,
        live_words: object.bool_or("liveWords", default.live_words)?,
        placement: object.bool_or("placement", default.placement)?,
        low_confidence_permille: object
            .whole_or("lowConfidencePermille", default.low_confidence_permille)?,
        third_hearing: object.bool_or("thirdHearing", default.third_hearing)?,
        switch_language_by_script: object
            .bool_or("switchLanguageByScript", default.switch_language_by_script)?,
    })
}

/// The keys of a language.
const LANGUAGE_KEYS: [&str; 20] = [
    "patterns",
    "code",
    "scripts",
    "words",
    "decisive",
    "digitsAreDecisive",
    "foreignSharePermille",
    "phantoms",
    "numberWords",
    "numberJoiners",
    "units",
    "decimalPoints",
    "commands",
    "equivalents",
    "trailingCommands",
    "digitZero",
    "undoLastSentence",
    "hiddenDecisive",
    "agreements",
    "nearHeadingPermille",
];

/// Reads a language: `code` and `scripts` are needed, the rest take `LanguageDraft::new`'s.
fn read_language(value: &Value, path: &str) -> Result<LanguageDraft, JsonProblem> {
    let object = Object::open(value, path, &LANGUAGE_KEYS)?;
    let scripts = object.array("scripts")?.into_iter();
    let scripts = scripts.map(|(script, at)| read_script(script, &at));
    let mut language = LanguageDraft::new(&object.string("code")?, &[]);
    language.scripts = scripts.collect::<Result<_, _>>()?;
    language.words = object.strings("words")?;
    language.decisive = object.strings("decisive")?;
    language.phantoms = object.strings("phantoms")?;
    language.number_joiners = object.strings("numberJoiners")?;
    language.decimal_points = object.strings("decimalPoints")?;
    let commands = object.array("commands")?.into_iter();
    language.commands = commands
        .map(|(command, at)| read_voice_command(command, &at))
        .collect::<Result<_, _>>()?;
    let patterns = object.array("patterns")?.into_iter();
    language.patterns = patterns
        .map(|(pattern, at)| read_pattern(pattern, &at))
        .collect::<Result<_, _>>()?;
    language.digits_are_decisive = object.bool_or("digitsAreDecisive", true)?;
    let share = language.foreign_share_permille;
    language.foreign_share_permille = object.whole_or("foreignSharePermille", share)?;
    let near = language.near_heading_permille;
    language.near_heading_permille = object.whole_or("nearHeadingPermille", near)?;
    let numbers = object.array("numberWords")?.into_iter();
    language.number_words = numbers
        .map(|(number, at)| read_number_word(number, &at))
        .collect::<Result<_, _>>()?;
    let units = object.array("units")?.into_iter();
    language.units = units
        .map(|(unit, at)| read_unit(unit, &at))
        .collect::<Result<_, _>>()?;
    let groups = object.array("equivalents")?.into_iter().map(|(group, at)| {
        let words = elements(group, &at)?.into_iter();
        words
            .map(|(word, at)| text(word, &at))
            .collect::<Result<Vec<_>, _>>()
    });
    language.equivalents = groups.collect::<Result<_, _>>()?;
    read_newer(&object, &mut language)?;
    Ok(language)
}

/// Reads the keys a language gained after 0.1.0: `trailingCommands`, `digitZero`,
/// `undoLastSentence`, `hiddenDecisive` and `agreements` (left out or `null`: the defaults).
fn read_newer(object: &Object<'_>, language: &mut LanguageDraft) -> Result<(), JsonProblem> {
    let trailing = object.array("trailingCommands")?.into_iter();
    language.trailing_commands = trailing
        .map(|(name, at)| command_named(&text(name, &at)?, &at))
        .collect::<Result<_, _>>()?;
    language.digit_zero = read_digit_zero(object)?;
    language.undo_last_sentence = object.bool_or("undoLastSentence", false)?;
    language.hidden_decisive = object.strings("hiddenDecisive")?;
    language.agreements = match object.get("agreements") {
        None | Some(Value::Null) => None,
        Some(_) => Some(object.strings("agreements")?),
    };
    Ok(())
}

/// Reads `digitZero`: one letter, the zero of the digits phrases are written in; left out: none.
fn read_digit_zero(object: &Object<'_>) -> Result<Option<char>, JsonProblem> {
    let Some(zero) = object.optional_string("digitZero")? else {
        return Ok(None);
    };
    let mut letters = zero.chars();
    match (letters.next(), letters.next()) {
        (Some(letter), None) => Ok(Some(letter)),
        (Some(_), Some(_)) | (None, _) => Err(JsonProblem::new(
            &object.path_of("digitZero"),
            "expected one letter, the zero of a script's digits",
        )),
    }
}

/// Reads `{ word, value }`: a number word such as "eighteen" and its value.
fn read_number_word(value: &Value, path: &str) -> Result<(String, u64), JsonProblem> {
    let object = Object::open(value, path, &["word", "value"])?;
    Ok((object.string("word")?, object.whole("value")?))
}

/// Reads `{ language, name }`: what the person calls a field in a language.
fn read_field_name(value: &Value, path: &str) -> Result<(String, String), JsonProblem> {
    let object = Object::open(value, path, &["language", "name"])?;
    Ok((object.string("language")?, object.string("name")?))
}

/// Reads `{ phrase, command }`: a phrase that is a command when said on its own
/// (`"undoLast"`, `"nextRow"`, `"newLine"`, `"newParagraph"`, `"fullStop"`, `"stopDictation"`,
/// `"nextField"` or `"previousField"`; the check refuses a command that takes heard words here).
fn read_voice_command(value: &Value, path: &str) -> Result<(String, VoiceCommand), JsonProblem> {
    let object = Object::open(value, path, &["phrase", "command"])?;
    let command = read_command_name(&object)?;
    Ok((object.string("phrase")?, command))
}

/// Reads `{ command, prefix, middle }`: a command with heard words, such as
/// `{ command: "change", prefix: "change", middle: "to" }`; `middle` may be left out.
fn read_pattern(value: &Value, path: &str) -> Result<CommandPattern, JsonProblem> {
    let object = Object::open(value, path, &["command", "prefix", "middle"])?;
    let command = read_command_name(&object)?;
    let middle = object.string_or_empty("middle")?;
    let prefix = object.string("prefix")?;
    Ok(CommandPattern {
        command,
        prefix,
        middle,
    })
}

/// The names of the spoken commands, in the order of `VoiceCommand`.
const COMMAND_NAMES: [&str; 11] = [
    "undoLast",
    "correctLast",
    "change",
    "nextRow",
    "goTo",
    "newLine",
    "newParagraph",
    "fullStop",
    "stopDictation",
    "nextField",
    "previousField",
];

/// Reads the `command` of an object by its name.
fn read_command_name(object: &Object<'_>) -> Result<VoiceCommand, JsonProblem> {
    let path = object.path_of("command");
    command_named(&text(object.required("command")?, &path)?, &path)
}

/// A spoken command by its name.
fn command_named(name: &str, path: &str) -> Result<VoiceCommand, JsonProblem> {
    Ok(match name {
        "undoLast" => VoiceCommand::UndoLast,
        "correctLast" => VoiceCommand::CorrectLast,
        "change" => VoiceCommand::Change,
        "nextRow" => VoiceCommand::NextRow,
        "goTo" => VoiceCommand::GoTo,
        "newLine" => VoiceCommand::NewLine,
        "newParagraph" => VoiceCommand::NewParagraph,
        "fullStop" => VoiceCommand::FullStop,
        "stopDictation" => VoiceCommand::StopDictation,
        "nextField" => VoiceCommand::NextField,
        "previousField" => VoiceCommand::PreviousField,
        _ => return Err(unknown_name(path, &COMMAND_NAMES)),
    })
}

/// Reads `{ word, written }`: a unit word such as "millimetres" and how it is written.
fn read_unit(value: &Value, path: &str) -> Result<(String, String), JsonProblem> {
    let object = Object::open(value, path, &["word", "written"])?;
    Ok((object.string("word")?, object.string("written")?))
}

/// The names of the scripts, in the order of `Script`.
const SCRIPTS: [(&str, Script); 8] = [
    ("latin", Script::Latin),
    ("bengali", Script::Bengali),
    ("devanagari", Script::Devanagari),
    ("arabic", Script::Arabic),
    ("cyrillic", Script::Cyrillic),
    ("greek", Script::Greek),
    ("han", Script::Han),
    ("other", Script::Other),
];

/// Reads a script's name.
fn read_script(value: &Value, path: &str) -> Result<Script, JsonProblem> {
    let name = text(value, path)?;
    let found = SCRIPTS.iter().find(|(known, _)| *known == name);
    found
        .map(|(_, script)| *script)
        .ok_or_else(|| unknown_name(path, &SCRIPTS.map(|(known, _)| known)))
}

/// Reads a recogniser: only `name` is needed.
fn read_recogniser(value: &Value, path: &str) -> Result<RecogniserDraft, JsonProblem> {
    let known = [
        "name",
        "languages",
        "answerBudgetMs",
        "fallback",
        "shortestMs",
    ];
    let object = Object::open(value, path, &known)?;
    Ok(RecogniserDraft {
        name: object.string("name")?,
        languages: object.strings("languages")?,
        answer_budget_ms: object.optional_whole("answerBudgetMs")?,
        fallback: object.bool_or("fallback", false)?,
        shortest_ms: object.whole_or("shortestMs", 0)?,
    })
}

/// A field read but not yet holding its own fields, with the field it belongs to.
struct FlatField {
    owner: Option<usize>,
    field: FieldDraft,
}

/// Reads `{ fields }`. Fields hold fields, so they are read without recursion: first into a
/// flat list in page order, each naming its owner, then put together from the last one back.
fn read_layout(value: &Value, path: &str) -> Result<LayoutDraft, JsonProblem> {
    let object = Object::open(value, path, &["fields"])?;
    Ok(LayoutDraft {
        fields: read_fields(object.array("fields")?)?,
    })
}

/// Reads one field as a layout holds it: `{ id, fields, holdsAlone, words, names }`, for
/// `{ kind: "addField", field }`. A wrong value names its path below `path`.
pub fn read_field(value: &Value, path: &str) -> Result<FieldDraft, JsonProblem> {
    let mut fields = read_fields(vec![(value, path.to_owned())])?;
    fields
        .pop()
        .ok_or_else(|| JsonProblem::new(path, "expected a field"))
}

/// Reads fields, each with its path, and the fields they hold, without recursion.
fn read_fields(top: Vec<(&Value, String)>) -> Result<Vec<FieldDraft>, JsonProblem> {
    let mut flat: Vec<FlatField> = Vec::new();
    let mut pending: Vec<(Option<usize>, &Value, String)> = Vec::new();
    pending.extend(top.into_iter().rev().map(|(field, at)| (None, field, at)));
    while let Some((owner, value, at)) = pending.pop() {
        let field = Object::open(
            value,
            &at,
            &["id", "fields", "holdsAlone", "words", "names"],
        )?;
        let index = flat.len();
        let inner = field.array("fields")?.into_iter().rev();
        pending.extend(inner.map(|(inner, at)| (Some(index), inner, at)));
        let draft = FieldDraft {
            id: field.string("id")?,
            fields: Vec::new(),
            holds_alone: field.bool_or("holdsAlone", false)?,
            words: field.strings("words")?,
            names: field
                .array("names")?
                .into_iter()
                .map(|(name, at)| read_field_name(name, &at))
                .collect::<Result<_, _>>()?,
        };
        flat.push(FlatField {
            owner,
            field: draft,
        });
    }
    Ok(assemble(flat))
}

/// A field as `read_field` reads it, with every key: `{ id, fields, holdsAlone, words, names }`,
/// a name being `{ language, name }`. Fields hold fields, so they are written without recursion:
/// first listed in page order, each naming its owner, then put together from the last one back.
#[must_use]
pub fn field_json(field: &FieldDraft) -> Value {
    let mut flat: Vec<(Option<usize>, &FieldDraft)> = Vec::new();
    let mut pending: Vec<(Option<usize>, &FieldDraft)> = vec![(None, field)];
    while let Some((owner, field)) = pending.pop() {
        let index = flat.len();
        flat.push((owner, field));
        pending.extend(field.fields.iter().rev().map(|inner| (Some(index), inner)));
    }
    let mut held: Vec<Vec<Value>> = vec![Vec::new(); flat.len()];
    let mut top = Value::Null;
    while let Some((owner, field)) = flat.pop() {
        let mut inner = held.pop().unwrap_or_default();
        inner.reverse();
        let names = field
            .names
            .iter()
            .map(|(language, name)| json!({ "language": language, "name": name }));
        let value = json!({
            "id": field.id, "fields": inner, "holdsAlone": field.holds_alone,
            "words": field.words, "names": names.collect::<Vec<Value>>(),
        });
        match owner.and_then(|index| held.get_mut(index)) {
            Some(list) => list.push(value),
            None => top = value,
        }
    }
    top
}

/// Puts flat fields together. An owner always stands before its fields, so going from the last
/// field back, each one is complete when it is moved into its owner.
fn assemble(mut flat: Vec<FlatField>) -> Vec<FieldDraft> {
    let mut top = Vec::new();
    while let Some(FlatField { owner, mut field }) = flat.pop() {
        field.fields.reverse();
        match owner.and_then(|index| flat.get_mut(index)) {
            Some(owner) => owner.field.fields.push(field),
            None => top.push(field),
        }
    }
    top.reverse();
    top
}

/// The limits with their keys, to read and write them all alike.
fn limit_values(limits: &mut LimitsDraft) -> [(&'static str, &mut u64); 22] {
    [
        ("keptSoundMsMax", &mut limits.kept_sound_ms_max),
        ("partMsMax", &mut limits.part_ms_max),
        ("partBudgetMs", &mut limits.part_budget_ms),
        ("partWaitMs", &mut limits.part_wait_ms),
        ("liveFirstMs", &mut limits.live_first_ms),
        ("liveEveryMs", &mut limits.live_every_ms),
        ("liveBudgetMs", &mut limits.live_budget_ms),
        ("placeBudgetMs", &mut limits.place_budget_ms),
        ("openPartsMax", &mut limits.open_parts_max),
        ("parallelHearingsMax", &mut limits.parallel_hearings_max),
        ("partsMax", &mut limits.parts_max),
        ("answerCharsMax", &mut limits.answer_chars_max),
        ("wordsPerSecondMax", &mut limits.words_per_second_max),
        ("wordsExtraMax", &mut limits.words_extra_max),
        ("partWordsMax", &mut limits.part_words_max),
        ("repeatsMax", &mut limits.repeats_max),
        ("itemsMax", &mut limits.items_max),
        ("itemSpansMax", &mut limits.item_spans_max),
        ("questionsMax", &mut limits.questions_max),
        ("eventsMax", &mut limits.events_max),
        ("partGapsMax", &mut limits.part_gaps_max),
        ("soundBlockMs", &mut limits.sound_block_ms),
    ]
}

/// Reads limits; each one left out keeps its default.
fn read_limits(value: &Value, path: &str) -> Result<LimitsDraft, JsonProblem> {
    let mut limits = LimitsDraft::default();
    let mut keys = LimitsDraft::default();
    let known = limit_values(&mut keys).map(|(key, _)| key);
    let object = Object::open(value, path, &known)?;
    for (key, slot) in limit_values(&mut limits) {
        *slot = object.whole_or(key, *slot)?;
    }
    Ok(limits)
}

/// Limits as JSON, every one by its key.
#[must_use]
pub fn limits_json(limits: &LimitsDraft) -> Value {
    let mut copy = limits.clone();
    let pairs = limit_values(&mut copy).map(|(key, value)| (key.to_owned(), Value::from(*value)));
    Value::Object(pairs.into_iter().collect::<Map<String, Value>>())
}

/// Checked settings as the `started` event shows them. The core's `Settings` lets its
/// recognisers and limits be read, but not its list of languages or of fields; those are what
/// the host gave to `Dictation.start`.
#[must_use]
pub fn settings_json(settings: &Settings) -> Value {
    let recognisers = (0..=u16::MAX)
        .map_while(|number| settings.recogniser(RecogniserNo(number)))
        .map(|recogniser| {
            json!({
                "name": recogniser.name(),
                "languages": recogniser.language_codes(),
                "answerBudgetMs": recogniser.answer_budget().0,
                "fallback": recogniser.is_fallback(),
                "shortestMs": recogniser.shortest().0,
            })
        });
    json!({
        "sampleRateHz": settings.sample_rate().0,
        "keepsSound": settings.keeps_sound(),
        "language": settings.starting_language(),
        "recognisers": recognisers.collect::<Vec<Value>>(),
        "fieldCount": settings.layout().len(),
        "limits": limits_json(settings.limits()),
        "secondHearing": settings.second_hearing(),
        "liveWords": settings.live_words(),
        "placement": settings.placement(),
        "lowConfidencePermille": settings.low_confidence().get(),
        "thirdHearing": settings.third_hearing(),
        "switchLanguageByScript": settings.switch_language_by_script(),
    })
}

/// The problems of a draft, each with its kind, its values and a readable message.
#[must_use]
pub fn problems_json(problems: &[SettingsProblem]) -> Value {
    Value::Array(problems.iter().map(problem_json).collect())
}

/// One problem.
fn problem_json(problem: &SettingsProblem) -> Value {
    match problem {
        SettingsProblem::OutOfRange { name, value } => json!({
            "kind": "outOfRange", "name": name, "value": value,
            "message": format!("{name} is out of its range: {value}"),
        }),
        SettingsProblem::Inconsistent { rule } => json!({
            "kind": "inconsistent", "rule": rule,
            "message": format!("these values do not fit together: {rule}"),
        }),
        SettingsProblem::TooMany { what, max } => json!({
            "kind": "tooMany", "what": what, "max": max,
            "message": format!("too many {what}: at most {max}"),
        }),
        SettingsProblem::BadName { what } => json!({
            "kind": "badName", "what": what,
            "message": format!("a {what} is empty or too long"),
        }),
        SettingsProblem::Duplicate { what, position } => json!({
            "kind": "duplicate", "what": what, "position": position,
            "message": format!("{what} at position {position} is used before"),
        }),
        SettingsProblem::Unknown { what, position } => json!({
            "kind": "unknown", "what": what, "position": position,
            "message": format!("unknown {what} at position {position}"),
        }),
        SettingsProblem::Missing { what } => json!({
            "kind": "missing", "what": what, "message": format!("missing: {what}"),
        }),
        SettingsProblem::TooDeep { position } => json!({
            "kind": "tooDeep", "position": position,
            "message": format!("the field at position {position} holds fields too deep"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english() -> LanguageDraft {
        let mut english = LanguageDraft::new("en", &[Script::Latin, Script::Greek]);
        english.words = vec!["listed".to_owned()];
        english.decisive = vec!["left".to_owned(), "no".to_owned()];
        english.digits_are_decisive = false;
        english.foreign_share_permille = 300;
        english.near_heading_permille = 250;
        english.phantoms = vec!["thank you".to_owned()];
        english.number_words = vec![("eighteen".to_owned(), 18), ("hundred".to_owned(), 100)];
        english.number_joiners = vec!["and".to_owned()];
        english.decimal_points = vec!["point".to_owned()];
        english.commands = vec![("scratch that".to_owned(), VoiceCommand::UndoLast)];
        english.units = vec![("millimetres".to_owned(), "mm".to_owned())];
        english.equivalents = vec![vec!["18".to_owned(), "eighteen".to_owned()]];
        english
    }

    fn draft() -> SettingsDraft {
        let mut local = RecogniserDraft::new("local");
        local.languages = vec!["en".to_owned()];
        local.answer_budget_ms = Some(2_000);
        local.fallback = true;
        local.shortest_ms = 100;
        let limits = LimitsDraft {
            part_ms_max: 20_000,
            repeats_max: 3,
            ..LimitsDraft::default()
        };
        SettingsDraft {
            sample_rate_hz: 8_000,
            keeps_sound: true,
            language: "en".to_owned(),
            languages: vec![english()],
            recognisers: vec![RecogniserDraft::new("cloud"), local],
            layout: LayoutDraft {
                fields: vec![
                    FieldDraft::plain("notes"),
                    FieldDraft {
                        id: "rows".to_owned(),
                        fields: vec![FieldDraft::plain("name"), FieldDraft::alone("side")],
                        holds_alone: false,
                        words: Vec::new(),
                        names: Vec::new(),
                    },
                    FieldDraft::plain("summary"),
                ],
            },
            limits,
            second_hearing: true,
            live_words: false,
            placement: false,
            low_confidence_permille: 400,
            third_hearing: false,
            switch_language_by_script: false,
        }
    }

    fn written() -> Value {
        json!({
            "sampleRateHz": 8000, "keepsSound": true, "language": "en",
            "languages": [{
                "code": "en", "scripts": ["latin", "greek"], "words": ["listed"],
                "decisive": ["left", "no"], "digitsAreDecisive": false,
                "foreignSharePermille": 300, "phantoms": ["thank you"],
                "numberWords": [
                    { "word": "eighteen", "value": 18 }, { "word": "hundred", "value": 100 },
                ],
                "numberJoiners": ["and"], "decimalPoints": ["point"],
                "commands": [{ "phrase": "scratch that", "command": "undoLast" }],
                "units": [{ "word": "millimetres", "written": "mm" }],
                "equivalents": [["18", "eighteen"]], "nearHeadingPermille": 250,
            }],
            "recognisers": [
                { "name": "cloud" },
                { "name": "local", "languages": ["en"], "answerBudgetMs": 2000, "fallback": true,
                    "shortestMs": 100 },
            ],
            "layout": { "fields": [
                { "id": "notes" },
                { "id": "rows",
                    "fields": [{ "id": "name" }, { "id": "side", "holdsAlone": true }] },
                { "id": "summary" },
            ] },
            "limits": { "partMsMax": 20000, "repeatsMax": 3 },
            "secondHearing": true, "liveWords": false, "placement": false,
            "lowConfidencePermille": 400,
        })
    }

    #[test]
    fn every_key_of_a_draft_is_read() {
        assert_eq!(read_settings(&written(), "settings"), Ok(draft()));
    }

    #[test]
    fn keys_left_out_take_the_core_defaults() {
        let short = json!({ "language": "en", "languages": [{ "code": "en", "scripts": [] }] });
        let read = read_settings(&short, "settings").unwrap();
        let mut expected = SettingsDraft {
            language: "en".to_owned(),
            ..SettingsDraft::default()
        };
        expected.languages.push(LanguageDraft::new("en", &[]));
        assert_eq!(read, expected);
    }

    #[test]
    fn limits_are_written_with_the_keys_they_are_read_by() {
        let limits = draft().limits;
        let written = limits_json(&limits);
        assert_eq!(read_limits(&written, "limits"), Ok(limits));
        assert_eq!(written.as_object().unwrap().len(), 22);
    }

    #[test]
    fn checked_settings_show_their_recognisers_and_limits() {
        let settings = Settings::check(&draft()).unwrap();
        let shown = settings_json(&settings);
        assert_eq!(shown["recognisers"][1]["name"], "local");
        assert_eq!(shown["recognisers"][1]["answerBudgetMs"], 2000);
        assert_eq!(shown["recognisers"][1]["shortestMs"], 100);
        assert_eq!(shown["recognisers"][0]["shortestMs"], 0);
        assert_eq!(shown["limits"]["partMsMax"], 20000);
        assert_eq!(shown["fieldCount"], 5);
        assert_eq!(shown["sampleRateHz"], 8000);
    }

    fn all_problems() -> Vec<(SettingsProblem, &'static str)> {
        vec![
            (
                SettingsProblem::OutOfRange {
                    name: "x",
                    value: 1,
                },
                "outOfRange",
            ),
            (
                SettingsProblem::Inconsistent { rule: "a <= b" },
                "inconsistent",
            ),
            (
                SettingsProblem::TooMany {
                    what: "fields",
                    max: 2,
                },
                "tooMany",
            ),
            (SettingsProblem::BadName { what: "field id" }, "badName"),
        ]
    }

    fn problems_with_positions() -> Vec<(SettingsProblem, &'static str)> {
        vec![
            (
                SettingsProblem::Duplicate {
                    what: "id",
                    position: 2,
                },
                "duplicate",
            ),
            (
                SettingsProblem::Unknown {
                    what: "language",
                    position: 0,
                },
                "unknown",
            ),
            (
                SettingsProblem::Missing {
                    what: "a recogniser",
                },
                "missing",
            ),
            (SettingsProblem::TooDeep { position: 4 }, "tooDeep"),
        ]
    }

    #[test]
    fn every_problem_has_its_kind_and_a_message() {
        let problems = all_problems().into_iter().chain(problems_with_positions());
        for (problem, kind) in problems {
            let written = problem_json(&problem);
            assert_eq!(written["kind"], kind);
            assert!(
                !written["message"].as_str().unwrap().is_empty(),
                "{written}"
            );
        }
    }

    #[test]
    fn a_wrong_script_or_key_names_its_path() {
        let mut wrong = written();
        wrong["languages"][0]["scripts"][1] = json!("klingon");
        let problem = read_settings(&wrong, "settings").unwrap_err();
        assert_eq!(problem.path, "settings.languages[0].scripts[1]");
        let mut wrong = written();
        wrong["layout"]["fields"][1]["fields"][0]["idd"] = json!("x");
        let problem = read_settings(&wrong, "settings").unwrap_err();
        assert_eq!(problem.path, "settings.layout.fields[1].fields[0]");
        let mut wrong = written();
        wrong["limits"]["partMsMax"] = json!(9_007_199_254_740_992_u64);
        let problem = read_settings(&wrong, "settings").unwrap_err();
        assert_eq!(problem.path, "settings.limits.partMsMax");
    }

    // covers: REQ-FIX-005
    #[test]
    fn the_keys_of_spoken_changes_are_read_and_may_be_left_out() {
        let mut written = written();
        written["languages"][0]["hiddenDecisive"] = json!(["rightward"]);
        written["languages"][0]["agreements"] = json!(["fine"]);
        let read = read_settings(&written, "settings").unwrap();
        assert_eq!(
            read.languages[0].hidden_decisive,
            vec!["rightward".to_owned()]
        );
        assert_eq!(read.languages[0].agreements, Some(vec!["fine".to_owned()]));
        written["languages"][0]["agreements"] = Value::Null;
        let read = read_settings(&written, "settings").unwrap();
        assert_eq!(read.languages[0].agreements, None);
        let plain = read_settings(&self::written(), "settings").unwrap();
        assert!(plain.languages[0].hidden_decisive.is_empty());
    }

    // covers: REQ-VOICE-006, REQ-DOUBT-013
    #[test]
    fn the_newer_language_keys_are_read_and_may_be_left_out() {
        let mut written = written();
        written["languages"][0]["trailingCommands"] = json!(["undoLast"]);
        written["languages"][0]["digitZero"] = json!("\u{09E6}");
        written["languages"][0]["undoLastSentence"] = json!(true);
        let read = read_settings(&written, "settings").unwrap();
        let language = &read.languages[0];
        assert_eq!(language.trailing_commands, vec![VoiceCommand::UndoLast]);
        assert_eq!(language.digit_zero, Some('\u{09E6}'));
        assert!(language.undo_last_sentence);
        let plain = read_settings(&self::written(), "settings").unwrap();
        assert!(plain.languages[0].trailing_commands.is_empty());
        assert_eq!(plain.languages[0].digit_zero, None);
        written["languages"][0]["digitZero"] = json!("01");
        let problem = read_settings(&written, "settings").unwrap_err();
        assert_eq!(problem.path, "settings.languages[0].digitZero");
        written["languages"][0]["digitZero"] = json!("0");
        written["languages"][0]["trailingCommands"] = json!(["later"]);
        let problem = read_settings(&written, "settings").unwrap_err();
        assert_eq!(problem.path, "settings.languages[0].trailingCommands[0]");
    }

    #[test]
    fn third_hearing_and_switching_by_script_are_read() {
        let mut written = written();
        written["thirdHearing"] = json!(true);
        written["switchLanguageByScript"] = json!(true);
        let read = read_settings(&written, "settings").unwrap();
        assert!(read.third_hearing && read.switch_language_by_script);
    }
}
