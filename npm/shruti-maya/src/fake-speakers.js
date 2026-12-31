// The fake hub's speakers, as the real hub's Kantha resolver gives them for what Maya's scripted
// recogniser says (`speakers`): a part with a host label is that label's speaker, every word, the
// same label the same speaker in every part; a part without one gets the recogniser's own turns,
// each label a new speaker (a recogniser's labels mean the same speaker only within one request).
// Speakers are numbered from 1 in the order they are met, never reused. The message comes after
// the part's phrase, is not numbered, and is kept (the last of each part) for a session that
// attaches; a restart forgets them, as the real hub's memory does.

/** The phrase's word times on the dictation's clock (16 kHz), from the words' seconds. */
export function timesOf(start, words) {
  return words.map((word) => ({ from: start + Math.round(word.start * 16_000), to: start + Math.round(word.end * 16_000) }));
}

/** The `speakers` message of a committed part, or null when nothing says who spoke it. */
export function speakersOf(r, part, label, words) {
  r.speakerKeys ??= new Map();
  r.people ??= new Map();
  const number = (key, role) => {
    if (!r.speakerKeys.has(key)) {
      const id = r.speakerKeys.size === 0 ? 1 : Math.max(...r.speakerKeys.values()) + 1;
      r.speakerKeys.set(key, id);
      r.people.set(id, { speaker: id, role: role ?? null, enrolled: null });
    }
    return r.speakerKeys.get(key);
  };
  const n = words?.length ?? 0;
  let turns = [];
  let speaker = null;
  if (label) {
    speaker = number(`role:${label}`, label);
    if (n > 0) turns = [{ fromWord: 0, toWord: n - 1, speaker, confidence: 1000 }];
  } else if (n > 0) {
    for (let i = 0; i < n; i++) {
      const id = number(`part:${part}:${words[i].speaker}`, null);
      const last = turns.at(-1);
      if (last && last.speaker === id) last.toWord = i;
      else turns.push({ fromWord: i, toWord: i, speaker: id, confidence: null });
    }
    // The speaker of most of the part (words are of equal length); a tie goes to the lower number.
    const count = new Map();
    for (const t of turns) count.set(t.speaker, (count.get(t.speaker) ?? 0) + t.toWord - t.fromWord + 1);
    speaker = [...count].sort((a, b) => b[1] - a[1] || a[0] - b[0])[0][0];
  }
  if (speaker === null) return null;
  const people = [...r.people.values()].sort((a, b) => a.speaker - b.speaker).map((p) => ({ ...p }));
  return { kind: "speakers", speakers: { part, speaker, turns, people } };
}
