// Settings shared by the tests: English, one recogniser, one field, no live words.
export function settings() {
  return {
    language: "en",
    languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no"] }],
    recognisers: [{ name: "local" }],
    layout: { fields: [{ id: "notes" }] },
    liveWords: false,
  };
}

/** One second of a tone at 16 kHz, never all silence. */
export function tone(length = 16000, seed = 1) {
  const pcm = new Int16Array(length);
  for (let index = 0; index < length; index += 1) {
    pcm[index] = ((index * 31 + seed) % 2000) | 1;
  }
  return pcm;
}
