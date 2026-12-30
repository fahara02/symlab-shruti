// Type declarations of @fhr-den/symlab-shruti, written by hand. They mirror the JSON shapes of
// the Rust crate shruti-wasm; docs/javascript.md of the repository describes each one.
//
// Conventions: keys are camelCase; an enum whose variants carry data is an object with a `kind`
// tag; an enum whose variants carry nothing is a string. Every number is a whole number from 0
// to Number.MAX_SAFE_INTEGER; a key whose value may be absent holds `null` in output and may be
// left out or `null` in input.

// ---------------------------------------------------------------------------------------------
// Settings (input)

/** A writing system an answer may use. */
export type Script =
  | "latin"
  | "bengali"
  | "devanagari"
  | "arabic"
  | "cyrillic"
  | "greek"
  | "han"
  | "other";

/** A language as the host writes it. */
export interface LanguageDraft {
  /** The code, such as "en". */
  code: string;
  /** Scripts an answer in this language may be written in. */
  scripts: Script[];
  /** Words recognisers should expect. Default: none. */
  words?: string[];
  /** Words whose change alters the meaning: sides, negations, units. Default: none. */
  decisive?: string[];
  /** Whether every word holding a digit is decisive. Default: true. */
  digitsAreDecisive?: boolean;
  /** Share of foreign letters above which an answer is refused, in thousandths. */
  foreignSharePermille?: number;
  /** Phrases recognisers write over silence; an answer that is only one of them is refused. */
  phantoms?: string[];
  /** Number words and their values, for the "number" rule. Default: none. */
  numberWords?: { word: string; value: number }[];
  /** Words that may stand inside a spoken number and add nothing, such as "and". */
  numberJoiners?: string[];
  /** Unit words and how they are written, for the "unit" rule. Default: none. */
  units?: { word: string; written: string }[];
  /** Words that start the decimal part of a spoken number, such as "point". */
  decimalPoints?: string[];
  /** Phrases that are commands when said on their own, such as "scratch that". */
  commands?: { phrase: string; command: VoiceCommand }[];
  /**
   * Commands with heard words in them: "no, <word>" (`correctLast`), "change <a> to <b>"
   * (`change`, with `middle` "to") and "go to <name>" (`goTo`). A phrase is a command only when
   * all of it fits. Default: none.
   */
  patterns?: { command: VoiceCommand; prefix: string; middle?: string }[];
  /** Groups of words that mean the same when two hearings are compared. Default: none. */
  equivalents?: string[][];
  /**
   * Fixed commands that also act at the end of a phrase, when they are a sentence of their own
   * or stand after a pause in the word times ("Twelve millimetres. Scratch that."). Each is
   * switched on by itself; a command that moves the cursor cannot be one. Default: none.
   */
  trailingCommands?: VoiceCommand[];
  /**
   * The zero of the digits phrases are written in, such as "০": digits a recogniser writes, and
   * those of the "number" rule, are written in its script. Default: digits as heard.
   */
  digitZero?: string;
  /**
   * "scratch that" takes back only the last sentence of a phrase (back to a sentence end or a
   * pause in the word times); a phrase of one sentence still goes whole. Default: false, the
   * whole phrase.
   */
  undoLastSentence?: boolean;
  /**
   * Longer words that hold a decisive word ("rightward", "left-to-right", "ডানদিকটা"): a spoken
   * change near one is not carried out (`hiddenInLongerWord`). Default: none.
   */
  hiddenDecisive?: string[];
  /**
   * Phrases of agreement: "no, that's right" is never a change. Left out or `null`: the
   * language's defaults, for English "that's right", "that is right" and "correct".
   */
  agreements?: string[] | null;
  /**
   * How far a phrase said alone may be from a field's spoken name (the layout's `names`) and
   * still be asked about as that heading misheard (question kind "nearHeading"), in letter
   * edits per thousand letters, 0 to 500; 0 never asks. Default: 300.
   */
  nearHeadingPermille?: number;
}

/** A recogniser as the host writes it. */
export interface RecogniserDraft {
  /** The host's name for it. */
  name: string;
  /** Language codes it serves; empty or left out: all. */
  languages?: string[];
  /** Time it has to answer; left out or null: the default. */
  answerBudgetMs?: number | null;
  /** Its text is a fallback's, shown as provisional. Default: false. */
  fallback?: boolean;
  /** The shortest part it is sent, in ms (0 to 10 000); a shorter part goes to the next. Default: 0, none. */
  shortestMs?: number;
}

/** A field. A field with fields of its own is a group whose fields repeat in rows. */
export interface FieldDraft {
  /** The field's id, unique in the layout. */
  id: string;
  /** The fields of a group. Default: none (a plain field). */
  fields?: FieldDraft[];
  /** The field takes a decisive word by itself. Default: false. */
  holdsAlone?: boolean;
  /** Words recognisers should expect while the cursor stands here (in the part's scripts). */
  words?: string[];
  /** What the person calls this field, per language, for "go to <name>". */
  names?: { language: string; name: string }[];
}

/** Limits; each one left out keeps its default (see docs/javascript.md for the list). */
export interface LimitsDraft {
  keptSoundMsMax?: number;
  partMsMax?: number;
  partBudgetMs?: number;
  partWaitMs?: number;
  liveFirstMs?: number;
  liveEveryMs?: number;
  liveBudgetMs?: number;
  placeBudgetMs?: number;
  openPartsMax?: number;
  parallelHearingsMax?: number;
  partsMax?: number;
  answerCharsMax?: number;
  wordsPerSecondMax?: number;
  wordsExtraMax?: number;
  partWordsMax?: number;
  repeatsMax?: number;
  itemsMax?: number;
  itemSpansMax?: number;
  questionsMax?: number;
  eventsMax?: number;
  partGapsMax?: number;
  soundBlockMs?: number;
}

/** Settings as the host writes them. Unknown keys are refused. */
export interface SettingsDraft {
  /** Samples per second of mono 16-bit sound. Default: 16000. */
  sampleRateHz?: number;
  /** The client keeps its sound and sends missing ranges again. Default: false. */
  keepsSound?: boolean;
  /** The code of the language the dictation starts in. */
  language: string;
  languages: LanguageDraft[];
  /** Recognisers in order of preference. */
  recognisers: RecogniserDraft[];
  layout?: { fields?: FieldDraft[] };
  limits?: LimitsDraft;
  /** Each part is heard a second time by another recogniser. Default: false. */
  secondHearing?: boolean;
  /** Live words are read while a part is spoken. Default: true. */
  liveWords?: boolean;
  /** Placements are asked for. Default: true. */
  placement?: boolean;
  /** Confidence below which a phrase is low, in thousandths. */
  lowConfidencePermille?: number;
  /** A decisive dispute is put to a third recogniser before the person is asked. Default: false. */
  thirdHearing?: boolean;
  /** An answer in another language's script has its part heard in that language. Default: false. */
  switchLanguageByScript?: boolean;
}

/** A problem `checkSettings` found. `message` is readable; the other keys are its data. */
export type SettingsProblem =
  | { kind: "outOfRange"; name: string; value: number; message: string }
  | { kind: "inconsistent"; rule: string; message: string }
  | { kind: "tooMany"; what: string; max: number; message: string }
  | { kind: "badName"; what: string; message: string }
  | { kind: "duplicate"; what: string; position: number; message: string }
  | { kind: "unknown"; what: string; position: number; message: string }
  | { kind: "missing"; what: string; message: string }
  | { kind: "tooDeep"; position: number; message: string };

// ---------------------------------------------------------------------------------------------
// Shapes used both ways

/** The id of a wish. */
export interface WishId {
  epoch: number;
  number: number;
}

/** Where heard words come from: a part's phrase, or an amendment made by answering. */
export type Source = { kind: "part"; part: number } | { kind: "amendment"; amendment: number };

/** Words from `start` up to, not including, `end`. */
export interface WordRange {
  start: number;
  end: number;
}

/** A run of heard words. */
export interface Span {
  source: Source;
  words: WordRange;
}

/** Where an item goes. `row` is 0 for a plain field and from 1 in a group's field. */
export type Place = { kind: "field"; field: string; row: number } | { kind: "instruction" } | { kind: "notPlaced" };

export type Certainty = "certain" | "toConfirm";

/** The person's reply to a question. `option` 0 keeps the words as first heard. */
export type Reply =
  | { kind: "choose"; option: number }
  | { kind: "typed"; text: string }
  | { kind: "dismiss" };

/** A command spoken as a phrase of its own. */
export type VoiceCommand =
  | "undoLast"
  | "correctLast"
  | "change"
  | "nextRow"
  | "goTo"
  /** Text commands: the phrase's words stay, written by the rule of the same name. */
  | "newLine"
  | "newParagraph"
  | "fullStop"
  /** A `spoken` event the host acts on by stopping the dictation. */
  | "stopDictation"
  /** The cursor moves; a `focusSet` event follows. */
  | "nextField"
  | "previousField";

/** Why a question was raised. */
export type QuestionKind = "heardDifferently" | "heardOnce" | "nearHeading";

/** A rule of the engine that writes heard words another way. */
export type Rule = "number" | "unit" | "newLine" | "newParagraph" | "fullStop";

/** The person's cursor. */
export interface Focus {
  field: string | null;
  row: number;
  only: boolean;
}

// ---------------------------------------------------------------------------------------------
// Commands (input)

export type WishFailed = "error" | "refused" | "unavailable";

/** An item a placer proposes: spans, never text. */
export interface ProposedItem {
  /** An engine's item to keep under this id; left out or null: a new one. */
  keep?: number | null;
  place: Place;
  /** Default: "certain". */
  certainty?: Certainty;
  spans: Span[];
}

/** A rule a placer asks for: for `span`, inside the item at position `item` of the proposal. */
export interface ProposedForm {
  item: number;
  rule: Rule;
  span: Span;
}

/** The answer to a wish. */
export type WishAnswer =
  /** Empty text means nothing was heard; `provisional` shows the words "to confirm". */
  | { kind: "heard"; text: string; confidence?: number | null; provisional?: boolean }
  | {
      kind: "heardTimed";
      text: string;
      confidence?: number | null;
      /** When each word was said, one per word, in milliseconds from the part's start. */
      times: { startMs: number; endMs: number }[];
      provisional?: boolean;
    }
  | { kind: "live"; text: string }
  | { kind: "placed"; items: ProposedItem[]; forms?: ProposedForm[] }
  | { kind: "failed"; why: WishFailed };

/** One command. Unknown keys are refused. */
export type Command =
  | { kind: "sound"; part: number; partStart: number; offset: number; pcm: number[] }
  /** `voiced` (default true): the host's speech detector heard a voice in the part. */
  | { kind: "cut"; part: number; partStart: number; length: number; voiced?: boolean }
  | { kind: "discard"; part: number }
  | { kind: "pause" }
  | { kind: "unpause" }
  | { kind: "language"; code: string }
  | { kind: "focus"; field?: string | null; row?: number; only?: boolean }
  | { kind: "undo"; part?: number | null }
  | { kind: "answer"; question: number; reply: Reply }
  | { kind: "edited"; items: number[] }
  /**
   * The text of a part that ended not heard or missing, come later; a spoken change waiting on
   * the part is carried out on it. Once per part, only for such a part.
   */
  | { kind: "lateText"; part: number; text: string }
  | { kind: "stop"; nextPart: number }
  | { kind: "tick" }
  | { kind: "result"; wish: WishId; answer: WishAnswer }
  /** A new `place` wish although nothing new was heard; after the one under way, if any. */
  | { kind: "placeAgain" }
  /** Adds a field, or a group with its fields, at the end of the layout; see `checkField`. */
  | { kind: "addField"; field: FieldDraft };

// ---------------------------------------------------------------------------------------------
// Steps (output)

export type Ignored = "unknownWish" | "lateAnswer" | "wrongKind" | "placementOff";

export type Refused =
  | { kind: "finished" }
  | { kind: "stopping" }
  | { kind: "paused" }
  | { kind: "gap"; expected: number }
  | { kind: "pastCut" }
  | { kind: "overLimit"; limit: string }
  | { kind: "conflict"; rule: string }
  | { kind: "unknownPart" }
  | { kind: "unknownQuestion" }
  | { kind: "unknownLanguage" }
  | { kind: "unknownField" }
  | { kind: "nothingToUndo" }
  /** `addField` with a field the layout check refuses; `checkField` lists why. */
  | { kind: "badField" };

/** The answer to a command. */
export type Answer =
  | { kind: "taken" }
  | { kind: "alreadyHad" }
  | { kind: "ignored"; why: Ignored }
  | { kind: "refused"; why: Refused }
  | { kind: "fault"; rule: string };

export type PlacementFault =
  | "stale"
  | "unknownField"
  | "badRow"
  | "emptySpan"
  | "spanOutOfRange"
  | "sourceGone"
  | "wordTwice"
  | "splitsDecisive"
  | "personsWords"
  | "unknownItem"
  | "personsItem"
  | "keptTwice"
  | "tooMany"
  | "formOutsideItem"
  | "ruleDoesNotApply";

/** Hear a part. Its sound: `dictation.wishSound(id)`, `samples` long. */
export interface HearWish {
  kind: "hear";
  id: WishId;
  part: number;
  recogniser: number;
  language: string;
  words: string[];
  sampleRate: number;
  samples: number;
  until: number;
  second: boolean;
  /**
   * The same for the same part, recogniser, language and sound, also after a rebuild: a key
   * for providers that take one for repeated requests. A 64-bit number, as decimal text.
   */
  requestKey: string;
}

/** Read the live words of an open part. Its sound: `dictation.wishSound(id)`. */
export interface ReadLiveWish {
  kind: "readLive";
  id: WishId;
  part: number;
  language: string;
  sampleRate: number;
  samples: number;
  until: number;
}

/** Place the whole dictation again; read `dictation.board()` to do it. */
export interface PlaceWish {
  kind: "place";
  id: WishId;
  ownerRevision: number;
  until: number;
  refused: PlacementFault | null;
}

/** The core no longer waits for this wish. */
export interface ForgetWish {
  kind: "forget";
  id: WishId;
}

export type Wish = HearWish | ReadLiveWish | PlaceWish | ForgetWish;

export interface LiveWords {
  part: number;
  settled: string;
  moving: string;
}

export type Note =
  | { kind: "cutByEngine"; part: number; length: number }
  | { kind: "sendAgainFrom"; part: number; offset: number };

export type AnswerFault =
  | "tooLong"
  | "tooManyWords"
  | "foreignScript"
  | "controlCharacters"
  | "badTimes"
  | "phantom"
  | "repeats";

export type Failure =
  | { kind: "hearingFailed"; part: number; recogniser: number; why: WishFailed }
  | { kind: "answerRefused"; part: number; recogniser: number; why: AnswerFault }
  | { kind: "hearingTimedOut"; part: number; recogniser: number }
  | { kind: "liveFailed"; part: number }
  | { kind: "placementRefused"; why: PlacementFault }
  | { kind: "placementFailed"; wish: WishId }
  | { kind: "wordsNotCovered"; count: number };

/** Everything one command caused. */
export interface Step {
  answer: Answer;
  events: Event[];
  wishes: Wish[];
  live: LiveWords[];
  notes: Note[];
  failures: Failure[];
  /** When to send a `tick`; null: nothing waits. */
  nextDeadline: number | null;
}

// ---------------------------------------------------------------------------------------------
// Events (output)

export interface Gap {
  from: number;
  to: number;
}

export interface Doubt {
  provisional: boolean;
  lowConfidence: boolean;
  unchecked: boolean;
  disputed: boolean;
  unasked: boolean;
}

export interface Phrase {
  part: number;
  start: number;
  length: number;
  text: string;
  language: string;
  recogniser: number;
  confidence: number | null;
  doubt: Doubt;
  gaps: Gap[];
  /** Where each word was said on the dictation's clock; empty without word times. */
  times: Gap[];
  /** Present (true) when the cut said no voice was heard, yet a recogniser wrote these words. */
  fromUnvoiced?: true;
}

export interface NotHeard {
  part: number;
  start: number;
  length: number;
  /** `tooShort` and `emptyAnswer`: a voice was heard here but nothing was understood.
   * `unvoiced`: silence (the cut said no voice was heard, and no words came); nothing to look at. */
  reason: "noRecogniser" | "allFailed" | "tooManyGaps" | "tooShort" | "emptyAnswer" | "unvoiced";
  gaps: Gap[];
}

/** Parts `part` to `last` that never arrived. */
export interface Missing {
  part: number;
  last: number;
  from: number;
  to: number | null;
}

/** Words an item writes by a rule: the rule, the heard words, and what the rule wrote. */
export interface Form {
  rule: Rule;
  span: Span;
  written: string;
}

export interface Item {
  id: number;
  owner: "engine" | "person";
  place: Place;
  certainty: Certainty;
  spans: Span[];
  /** The words of its spans joined by one space, with what its forms wrote in their place. */
  text: string;
  disputes: number[];
  forms: Form[];
}

export type Change =
  | { kind: "added"; item: Item }
  | { kind: "replaced"; item: Item }
  | { kind: "removed"; id: number };

export interface Placement {
  revision: number;
  changes: Change[];
}

/**
 * What every question carries, whatever its kind. A page that does not know a kind still shows
 * the question by `text` and `options`: unknown kinds may be ignored for events and wishes, never
 * for questions.
 */
export interface QuestionBase {
  id: number;
  kind: string;
  part: number;
  /** The phrase's words the question holds. */
  words: WordRange;
  /** The words to show: option 0, as written now (empty when only a second hearing has words). */
  text: string;
  /** The choices; 0 keeps the words. */
  options: string[];
  /** The option two of three hearings agree on, or null. A hint: the person still decides. */
  recommended: number | null;
}

export interface Question extends QuestionBase {
  /** "nearHeading": a phrase alone close to a field's spoken name; option 1 is the name. */
  kind: QuestionKind;
}

/** Checked settings as the `started` event shows them. */
export interface CheckedSettings {
  sampleRateHz: number;
  keepsSound: boolean;
  language: string;
  recognisers: { name: string; languages: string[]; answerBudgetMs: number; fallback: boolean; shortestMs: number }[];
  fieldCount: number;
  limits: Required<LimitsDraft>;
  secondHearing: boolean;
  liveWords: boolean;
  placement: boolean;
  lowConfidencePermille: number;
  thirdHearing: boolean;
  switchLanguageByScript: boolean;
}

export type EventKind =
  | { kind: "started"; settings: CheckedSettings }
  | { kind: "rebuilt"; epoch: number }
  | { kind: "phrase"; phrase: Phrase }
  | { kind: "notHeard"; notHeard: NotHeard }
  | { kind: "discarded"; part: number }
  | { kind: "missing"; missing: Missing }
  | { kind: "languageSet"; from: number; code: string }
  | { kind: "focusSet"; focus: Focus }
  | { kind: "paused" }
  | { kind: "unpaused" }
  | { kind: "undone"; part: number; kept: number[] }
  | { kind: "edited"; items: number[] }
  | { kind: "placed"; placement: Placement }
  | { kind: "asked"; question: Question }
  | { kind: "answered"; question: number; reply: Reply }
  | { kind: "stopping"; nextPart: number }
  | { kind: "leftNotPlaced"; why: PlacementFault }
  | { kind: "spoken"; part: number; command: VoiceCommand }
  | { kind: "corrected"; target: Span; with: Span }
  | { kind: "notCarriedOut"; change: UnmadeChange }
  | { kind: "lateText"; part: number; text: string }
  | { kind: "placeAsked" }
  /** `field` has every key: `{ id, fields, holdsAlone, words, names }`. */
  | { kind: "fieldAdded"; field: Required<FieldDraft> }
  | { kind: "finished"; phrases: number; revision: number };

/** Why a spoken change was not carried out. */
export type NotCarriedOut =
  /** What it means may be in a part not heard; it waits for that part's text (`lateText`). */
  | { kind: "targetUnknown"; missingPart: number }
  | { kind: "noTarget" }
  | { kind: "severalTargets" }
  | { kind: "alreadyThatValue" }
  /** A decisive word may be hidden in this longer word (`hiddenDecisive`). */
  | { kind: "hiddenInLongerWord"; word: string }
  /** The person's item holding the words; `null` for text they typed in answer. */
  | { kind: "belongsToPerson"; item: number | null }
  | { kind: "waitsOnQuestion"; question: number };

/** A spoken change not carried out: its phrase stays as words. */
export interface UnmadeChange {
  /** The command's part. */
  part: number;
  command: VoiceCommand;
  reason: NotCarriedOut;
  /** The part not heard it waits on, or `null`. */
  waitsFor: number | null;
}

/** A numbered event: its number from 1, its moment, its kind and what the kind carries. */
export type Event = { seq: number; at: number } & EventKind;

// ---------------------------------------------------------------------------------------------
// The board (output)

/** One live word in spoken order. */
export interface ReadingWord {
  source: Source;
  word: number;
  text: string;
}

export interface Board {
  /** Every item, by id. */
  items: Item[];
  /** The open questions, by id. */
  questions: Question[];
  /** Every live word, phrase by phrase in spoken order, answers where their words stood. */
  reading: ReadingWord[];
  /**
   * "Not placed" items the core would make for every run of words no item or question holds,
   * with ids from the next free one. Not on the board yet: what a placer leaves out.
   */
  leftOut: Item[];
  focus: Focus;
  /**
   * The ids of `items` in spoken order, by the first word of each: the order to show the items
   * of one field in. A late answer's words stand where they were said; the next item stands
   * after an item the person typed on.
   */
  spokenOrder: number[];
  /**
   * Spoken changes not carried out, by part, each with why; their words stay. One that waits
   * on a part not heard names it in `waitsFor`.
   */
  changesNotMade: UnmadeChange[];
  /**
   * What each carried-out spoken change of a decisive word reads now and read before, to
   * confirm: show "right (was left)". Its items are shown to confirm.
   */
  changedReadings: { source: Source; now: string; was: string }[];
}

/** The reading of one phrase: these words stand in the place of its earlier words. */
export interface PhraseReading {
  part: number;
  /** Empty when no word of the phrase is live any more. */
  words: ReadingWord[];
}

/** What changed on the board after event `since`, up to event `seq`. */
export type BoardChanges =
  | {
      kind: "changes";
      since: number;
      /** The last event included: ask from here next time. */
      seq: number;
      /** Items added or changed, as they are now, by id. */
      items: Item[];
      /** Ids of items taken off the board. */
      removed: number[];
      /** The reading of each changed phrase, in spoken order. */
      reading: PhraseReading[];
      /** Whole, as in `Board`. */
      questions: Question[];
      /** Whole, as in `Board`. */
      leftOut: Item[];
      focus: Focus;
      /** Whole, as in `Board`: the ids of `items` in spoken order. */
      spokenOrder: number[];
      /** Whole, as in `Board`. */
      changedReadings: { source: Source; now: string; was: string }[];
      /** Whole, as in `Board`. */
      changesNotMade: UnmadeChange[];
    }
  /** The event asked about is not one of the dictation's yet: read the whole board. */
  | { kind: "readWhole"; seq: number };

/** A board kept up to date from `boardChanges`. */
export class BoardView {
  /** The last event the view has seen; 0 before the first update. */
  seq: number;
  /** Asks the dictation what changed since `seq` and applies it. */
  update(dictation: Dictation): this;
  /** Applies changes; false for `readWhole`. */
  apply(changes: BoardChanges): boolean;
  /** The board in the shape of `dictation.board()`. */
  board(): Board;
}

/** A run of parts, first and last. */
export interface PartRun {
  first: number;
  last: number;
}

/** What still stands between a dictation and its signature. */
export interface Readiness {
  /** Nothing doubtful is left: every list is empty but `instructions`. */
  ready: boolean;
  /** The dictation broke a rule of its own. */
  broken: boolean;
  questions: number[];
  toConfirm: number[];
  /** Runs of live words no item or question holds. */
  notPlaced: Span[];
  shownNotPlaced: number[];
  instructions: number[];
  notHeard: number[];
  missing: PartRun[];
  beingHeard: number[];
  awaited: PartRun | null;
}

/** One line of the history; a placement gives one line per item. */
export type HistoryEntry = { seq: number; at: number } & (
  | { kind: "started"; language: string }
  | { kind: "rebuilt"; epoch: number }
  | { kind: "heard"; part: number; language: string; recogniser: number; text: string; doubt: Doubt }
  | { kind: "notHeard"; part: number; reason: string }
  | { kind: "discarded"; part: number }
  | { kind: "missing"; first: number; last: number }
  | { kind: "languageSet"; from: number; code: string }
  | { kind: "focusSet"; focus: Focus }
  | { kind: "paused" }
  | { kind: "unpaused" }
  | { kind: "placed"; item: number; place: Place; text: string; certainty: Certainty; new: boolean }
  | { kind: "removed"; item: number }
  | { kind: "undone"; part: number; kept: number[] }
  | { kind: "edited"; items: number[] }
  | {
      kind: "asked";
      question: number;
      questionKind: QuestionKind;
      part: number;
      text: string;
      options: string[];
      recommended: number | null;
    }
  | { kind: "answered"; question: number; reply: Reply }
  | { kind: "spoken"; part: number; command: VoiceCommand }
  | { kind: "corrected"; target: Span; replaced: string; with: string }
  | { kind: "notCarriedOut"; part: number; command: VoiceCommand; reason: NotCarriedOut }
  | { kind: "lateText"; part: number; text: string }
  | { kind: "leftNotPlaced"; why: PlacementFault }
  | { kind: "stopping"; nextPart: number }
  | { kind: "finished"; phrases: number; revision: number }
  | { kind: "placeAsked" }
  | { kind: "fieldAdded"; field: string }
);

// ---------------------------------------------------------------------------------------------
// Placing by rules (output and input)

/** One field as the rule placer reads it, in the order the fields stand on the page. */
export interface PlaceField {
  /** A field of the layout that takes words (not a group itself). */
  id: string;
  /** The heading as written; said alone, it makes this field the current one. Default: none. */
  title?: string | null;
  /** Other names the heading is said by, in any language. */
  otherNames?: string[] | null;
  /** Words and phrases that point to this field. */
  terms?: string[] | null;
}

/** The fields the rule placer may use. Unknown keys are refused. */
export interface PlaceDescription {
  fields?: PlaceField[] | null;
}

/** A description given as an object or already as JSON text. */
export type PlaceDescriptionInput = PlaceDescription | string;

/** Where the rule placer puts words; a spoken heading is an `instruction`. */
export type RulePlace = Place | { kind: "instruction" };

/** An item the rule placer proposes: spans, never text. */
export interface RulePlacedItem {
  /** The engine's item kept under this id, or null for a new one. */
  keep: number | null;
  place: RulePlace;
  certainty: Certainty;
  spans: Span[];
}

/** The rule placer's answer to a `place` wish, for a `result` command. */
export interface RulePlacedAnswer {
  kind: "placed";
  items: RulePlacedItem[];
  forms: ProposedForm[];
}

// ---------------------------------------------------------------------------------------------
// Functions and the class

/** Settings given as an object, or as JSON text. */
export type SettingsInput = SettingsDraft | string;

/** A command given as an object, or as JSON text. */
export type CommandInput = Command | string;

/** A moment or a count: a whole number from 0 to Number.MAX_SAFE_INTEGER, or such a BigInt. */
export type Whole = number | bigint;

/**
 * The problems of a settings draft; `[]` when it is valid.
 * @throws Error when the value is not a settings draft (bad JSON, a wrong type, an unknown key).
 */
export function checkSettings(settings: SettingsInput): SettingsProblem[];

/** An Error thrown by `Dictation.start` for settings with problems. */
export interface SettingsError extends Error {
  problems: SettingsProblem[];
}

/** One dictation. */
export class Dictation {
  private constructor();

  /**
   * Starts a dictation at `nowMs` on the host's clock.
   * @throws SettingsError when the settings have problems; Error for bad JSON.
   */
  static start(settings: SettingsInput, nowMs: Whole): { dictation: Dictation; step: Step };

  /**
   * Takes one command at `nowMs`; returns everything it caused.
   * @throws Error for bad JSON or a bad moment; the core's own answers are in `step.answer`.
   */
  step(nowMs: Whole, command: CommandInput): Step;

  /** The fast path for sound: the same as a `sound` command, without JSON. */
  sound(nowMs: Whole, part: number, partStart: Whole, offset: Whole, pcm: Int16Array): Step;

  /** The sound of an awaited `hear` or `readLive` wish; undefined once answered or forgotten. */
  wishSound(id: WishId): Int16Array | undefined;

  /**
   * The problems an `addField` command would meet with this field, as `checkSettings` gives
   * them; `[]` when it would be added. Changes nothing.
   * @throws Error when the value is not a field at all (bad JSON, a wrong type, an unknown key).
   */
  checkField(field: FieldDraft | string): SettingsProblem[];

  /**
   * What goes between words a person typed and words said after them, by the joining rule of
   * the language `code` (the dictation's language when left out). Changes nothing.
   * @throws Error when `code` is not a language of these settings.
   */
  afterTyped(typed: string, said: string, code?: string): AfterTyped;

  /** Items, open questions, the reading in spoken order, and the focus. */
  board(): Board;

  /** The events numbered after `afterSeq`; 0 or left out: all of them. */
  events(afterSeq?: Whole): Event[];

  /**
   * What changed on the board after event `sinceSeq` (0: the whole board as changes). Costs as
   * much as the change, not the length of the dictation. An event not reached yet answers
   * `{ kind: "readWhole" }`, never a partial list. `BoardView` applies the changes.
   */
  boardChanges(sinceSeq: Whole): BoardChanges;

  /**
   * Answers a `place` wish by the rules of the `shruti-place` crate, from this dictation's
   * board and the fields' description: the same answer as the crate's.
   * @throws Error for a wish that is not a `place` wish, or a description that is not one or
   * does not fit the layout (every fault named).
   */
  placeByRules(wish: PlaceWish | string, description: PlaceDescriptionInput): RulePlacedAnswer;

  /** What still stands between the dictation and its signature. Changes nothing. */
  readiness(): Readiness;

  /** The events read as a history a person can follow. */
  history(): HistoryEntry[];

  /** Gives the dictation's memory back; any later call throws. */
  free(): void;
}

/** One sentence or two, and why. */
export type Join = "one" | "two" | "unsure";

/** Why the joining rule decided as it did. */
export type JoinReason =
  | "leftCannotEnd"
  | "rightGivesHead"
  | "rightCannotBegin"
  | "leftIsAnswer"
  | "command"
  | "rightBegins"
  | "pauseAgainstText"
  | "openObject"
  | "openGenitive";

/**
 * What goes between typed words and said words: `between` is a space (one sentence) or the
 * language's stop and a space (two); `null` means the said words go in an item of their own,
 * shown to confirm when `join` is `"unsure"`.
 */
export interface AfterTyped {
  join: Join;
  reason: JoinReason;
  between: string | null;
}
