/**
 * Typed words, for a visitor without a microphone: what they type is "heard" by a recogniser that answers with the
 * typed text, over a part of quiet sound, so it goes through the same engine and placer as spoken words. Nothing is
 * added to it; the card says that it was typed.
 */

/** Quiet sound long enough to hold the words: the engine refuses more words than a part's length can hold. */
export function typedSound(text) {
  const words = text.split(/\s+/).filter(Boolean).length;
  const samples = Math.round(Math.max(1, words * 0.45) * 16_000);
  const pcm = new Int16Array(samples - (samples % 320) + 320);
  // A faint hum, so the part is not empty sound; nobody hears it and no model reads it.
  for (let index = 0; index < pcm.length; index++) pcm[index] = Math.round(40 * Math.sin(index / 9));
  return pcm;
}

/** Ears that answer from what was typed for each part. */
export function typedEars(typed) {
  const later = (value) => new Promise((resolve) => setTimeout(() => resolve(value), 60 + Math.random() * 120));
  return {
    hear(name, wish) {
      const text = typed.get(wish.part);
      if (text === undefined) return Promise.reject(new Error("nothing typed for this part"));
      return later(text);
    },
    live: () => Promise.reject(new Error("typed words have no live words")),
  };
}
