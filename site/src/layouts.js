/**
 * The lab's one form: a New Year card with two fields, a name and a wish. It gives the engine its layout and the
 * page's small placer its headings. The engine knows nothing of what a field means; only these lists do.
 */

/** English for the card: which words decide the meaning, and the phrases a model writes over silence. */
export const english = {
  code: "en",
  /** A second hearing that differs in one of these words is a question, never a silent choice. */
  decisive: [
    "no", "not", "never", "none", "without", "nothing", "less", "more",
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "twenty", "thirty", "forty", "fifty", "hundred", "thousand",
  ],
  /** Phrases a model writes over silence or noise: an answer that is only one of them is refused. */
  phantoms: ["thank you", "thanks for watching", "thank you for watching", "you", "bye", "the end", "and", "the", "a", "oh", "um", "uh"],
  numberJoiners: ["and"],
  /** Said on its own, this phrase takes back the last thing said instead of being written. */
  commands: [{ phrase: "scratch that", command: "undoLast" }],
}; // prettier-ignore

/**
 * What a person says to move to a field. A `command` is heard and shown, but not written in the field ("my name
 * is"); an `opening` moves to the field and stays in it, because it belongs to what is said ("I wish", "I hope").
 * A `greeting` is a command only at the start of a part that goes to the name ("hi, I'm").
 */
export const card = {
  id: "new-year",
  title: "New Year card",
  fields: [
    {
      id: "name",
      label: "From",
      prompt: "Say your name",
      commands: ["my name is", "my name's", "the name is", "name"],
      greetings: ["hello my name is", "hi my name is", "hello i'm", "hi i'm", "hello i am", "hi i am", "hi this is",
        "hello this is", "i'm", "i am", "this is", "it's", "call me", "hello", "hi"],
    },
    {
      id: "wish",
      label: "My wish for the new year",
      prompt: "Now say your wish",
      commands: ["and my new year wish is", "and my wish is", "and my wish", "my new year wish is", "my new year's wish is",
        "new year wish", "my wish is", "my wish", "wish"],
      openings: ["i wish", "i hope", "i want", "i would like", "i'd like", "may", "let"],
    },
  ],
  /** A part that goes to the name but holds more words than this, and no name command, is a wish said first. */
  nameWordsMax: 4,
}; // prettier-ignore

/** The layout as the engine's settings write it. */
export function engineLayout(form = card) {
  return {
    fields: form.fields.map((field) => ({
      id: field.id,
      fields: [],
      holdsAlone: false,
      words: [],
      names: field.commands.map((name) => ({ language: "en", name })),
    })),
  };
}
