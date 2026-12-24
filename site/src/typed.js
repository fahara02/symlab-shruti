/**
 * Typed hearings: no model, no microphone. The person types what each of two hearings heard, and the page gives the
 * engine a part of quiet sound in which those words were "heard". It shows, without luck, what the engine does when
 * two hearings differ in a decisive word: it asks.
 */

/**
 * Pairs that differ in a side, a negation or a number; one that differs only in a harmless word; and a phrase that
 * models invent over silence, which the engine refuses from both hearings.
 */
export const TYPED_PRESETS = [
  { first: "side left", second: "side right" },
  { first: "comments no crack seen", second: "comments crack seen" },
  { first: "quantity fifteen", second: "quantity fifty" },
  { first: "measurement twelve millimetres", second: "measurement twelve mm" },
  { first: "action seal the joint", second: "action seal a joint" },
  { first: "thank you", second: "thank you" },
];

/** Quiet sound long enough to hold the words: the engine refuses more words than a part's length can hold. */
export function typedSound(text) {
  const words = text.split(/\s+/).filter(Boolean).length;
  const samples = Math.round(Math.max(1, words * 0.45) * 16_000);
  const pcm = new Int16Array(samples - (samples % 320) + 320);
  // A faint hum, so the part is not empty sound; nobody hears it and no model reads it.
  for (let index = 0; index < pcm.length; index++) pcm[index] = Math.round(40 * Math.sin(index / 9));
  return pcm;
}

/**
 * Ears that answer from the typed pairs: recogniser 0 ("first") gives the first text, the second the other.
 */
export function typedEars(typed) {
  const later = (value) => new Promise((resolve) => setTimeout(() => resolve(value), 120 + Math.random() * 180));
  return {
    hear(name, wish) {
      const pair = typed.get(wish.part);
      if (!pair) return Promise.reject(new Error("nothing typed for this part"));
      return later(name === "first" ? pair[0] : pair[1]);
    },
    live: () => Promise.reject(new Error("typed hearings have no live words")),
  };
}
