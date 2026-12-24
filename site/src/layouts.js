/**
 * The three forms of the lab. Each gives the engine its layout (field ids, rows, fields that take a decisive word by
 * itself) and gives the page's small rule placer its headings and terms. The engine knows nothing of what a field
 * means; only these lists do.
 */

/** English for every form: which words decide the meaning, and which forms of a word mean the same. */
export const english = {
  code: "en",
  decisive: [
    "left", "right", "no", "not", "never", "none", "without", "nothing",
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand",
    "millimetres", "centimetres", "metres",
  ],
  /** Phrases a model writes over silence or noise: an answer that is only one of them is refused. */
  phantoms: ["thank you", "thanks for watching", "thank you for watching", "you", "bye", "the end", "and", "the", "a", "oh", "um", "uh"],
  numberJoiners: ["and"],
  units: [
    { word: "millimetres", written: "mm" }, { word: "millimeters", written: "mm" },
    { word: "centimetres", written: "cm" }, { word: "centimeters", written: "cm" },
    { word: "metres", written: "m" }, { word: "meters", written: "m" },
  ],
  /** Said on their own, these phrases steer the dictation instead of being written. */
  commands: [
    { phrase: "scratch that", command: "undoLast" },
    { phrase: "next row", command: "nextRow" },
  ],
  /** Commands with heard words in them: "no, left", "change twelve to fifteen", "go to notes". */
  patterns: [
    { command: "correctLast", prefix: "no" },
    { command: "change", prefix: "change", middle: "to" },
    { command: "goTo", prefix: "go to" },
  ],
  /** Each group holds at most one decisive word: the other spellings compare equal to it. */
  equivalents: [
    ["millimetres", "millimeters", "mm"],
    ["centimetres", "centimeters", "cm"],
    ["metres", "meters", "m"],
  ],
}; // prettier-ignore

const ONES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
  "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
const TENS = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
/** Number words and their values, for the engine's rule that writes numbers as digits. */
english.numberWords = [
  ...ONES.map((word, value) => ({ word, value })),
  ...TENS.map((word, index) => ({ word, value: (index + 2) * 10 })),
  { word: "hundred", value: 100 },
  { word: "thousand", value: 1000 },
];

/**
 * A field: `id` for the engine, `label` for the page, `heading` and `names` are what a person says to go there,
 * `terms` send a sentence there when no heading was said, `alone` lets it take a side or number by itself, and
 * `forms` asks the engine to write numbers and units there by its named rules.
 */
export const layouts = [
  {
    id: "inspection",
    title: "Site inspection report",
    short: "Inspection",
    serial: "Form IR-7",
    hint: "Say a heading, then what belongs under it: “location north stair”, “side left”, “defects no crack seen”.",
    fields: [
      { id: "location", label: "Location", heading: "location", names: ["place", "area"], terms: ["stair", "stairs", "wall", "floor", "roof", "ceiling", "basement", "corridor", "room"] },
      { id: "side", label: "Side", heading: "side", names: ["which side"], terms: [], alone: true, wide: false },
      { id: "defects", label: "Defects", heading: "defects", names: ["defect", "observed"], terms: ["crack", "cracks", "damp", "rust", "leak", "stain", "loose", "broken", "damage", "seen"], tall: true },
      { id: "measurement", label: "Measurement", heading: "measurement", names: ["measured", "size"], terms: ["millimetres", "millimeters", "centimetres", "centimeters", "metres", "meters"], alone: true, forms: true },
      { id: "action", label: "Action", heading: "action", names: ["actions", "next step"], terms: ["repair", "replace", "seal", "paint", "monitor", "clean", "fix"], tall: true },
      { id: "remarks", label: "Remarks", heading: "remarks", names: ["remark", "notes", "note"], terms: [] },
    ],
  },
  {
    id: "order",
    title: "Order form",
    short: "Order",
    serial: "Form OF-2",
    hint: "Each “item” starts a new line: “item fire door”, “quantity four”, “size twenty five millimetres”, “side left”. Numbers and units are written by the engine’s named rules.",
    fields: [
      { id: "deliver-to", label: "Deliver to", heading: "deliver to", names: ["delivery address", "address", "site"], terms: [] },
      {
        id: "lines",
        label: "Lines",
        rows: 4,
        fields: [
          { id: "item", label: "Item", heading: "item", names: ["next item", "product", "article"], terms: ["door", "doors", "hinge", "hinges", "handle", "handles", "panel", "panels", "frame"], startsRow: true },
          { id: "quantity", label: "Qty", heading: "quantity", names: ["how many", "count"], terms: [], alone: true, forms: true },
          { id: "size", label: "Size", heading: "size", names: ["width", "thickness"], terms: [], alone: true, forms: true },
          { id: "hinge-side", label: "Side", heading: "side", names: ["hinge side", "handed"], terms: [], alone: true },
        ],
      },
      { id: "deliver-by", label: "Deliver by", heading: "deliver by", names: ["delivery date", "needed by"], terms: ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "week", "tomorrow"] },
      { id: "notes", label: "Notes", heading: "notes", names: ["note", "remarks"], terms: [], tall: true },
    ],
  },
  {
    id: "meeting",
    title: "Meeting note",
    short: "Meeting",
    serial: "Form MN-1",
    hint: "Say “decisions”, “actions” or “notes”, then speak freely. Words with no heading wait in “not placed”.",
    fields: [
      { id: "topic", label: "Topic", heading: "topic", names: ["subject", "about"], terms: [] },
      { id: "decisions", label: "Decisions", heading: "decisions", names: ["decision", "we decided"], terms: ["agreed", "decided", "approved"], tall: true },
      { id: "actions", label: "Actions", heading: "actions", names: ["action", "action points", "to do"], terms: ["will", "send", "prepare", "call", "book", "check"], tall: true },
      { id: "notes", label: "Notes", heading: "notes", names: ["note", "other"], terms: [], tall: true },
    ],
  },
]; // prettier-ignore

/** Every field of a layout that holds words (groups are walked into), with its group, if any. */
export function leafFields(layout) {
  const leaves = [];
  for (const field of layout.fields) {
    if (field.fields) for (const inner of field.fields) leaves.push({ ...inner, group: field });
    else leaves.push(field);
  }
  return leaves;
}

/** The layout as the engine's settings write it. */
export function engineLayout(layout) {
  const draft = (field) => ({
    id: field.id,
    fields: (field.fields ?? []).map(draft),
    holdsAlone: Boolean(field.alone),
    // The field's own terms go with every hearing while the cursor stands in it.
    words: field.fields ? [] : [...new Set(field.terms ?? [])],
    // What the person calls the field, for "go to <name>".
    names: field.fields
      ? []
      : [...new Set([field.heading, ...(field.names ?? [])].filter(Boolean))].map((name) => ({ language: "en", name })),
  });
  return { fields: layout.fields.map(draft) };
}
