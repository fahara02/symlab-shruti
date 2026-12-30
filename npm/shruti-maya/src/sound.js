// Synthetic speech: no recordings. A "word" is a voiced burst (two tones under a raised-cosine
// envelope, a little seeded noise), words are separated by short gaps, phrases by pauses, and the
// room is a low seeded hiss. Every word's place is known to the sample, so a cut can be judged
// against word timings (mid-word or not), and the same seed gives the same samples.

export const RATE = 16_000;
export const FRAME = 320; // 20 ms, as Ison's frames
/** Room hiss amplitude (peak) between words: well under the detector's floor. */
export const ROOM = 30;
/** A normal voice: about -20 dBFS RMS. */
export const NORMAL_RMS = 3_277;

const ms = (n) => Math.round((n * RATE) / 1000);

/**
 * A speech plan from a generator: `segments` of `{ kind: "speech", ms }`, `{ kind: "pause", ms }`
 * or `{ kind: "silence", ms }` (pure digital silence, zeros). Speech segments are split into words
 * of 180 to 520 ms with gaps of 40 to 90 ms. `level`: the voice's RMS (default NORMAL_RMS).
 * Returns `{ samples: Int16Array, words: [{ start, end }], voiced: [{ start, end }] }`.
 */
export function speech(rand, segments, { level = NORMAL_RMS, room = ROOM } = {}) {
  const total = segments.reduce((sum, s) => sum + ms(s.ms), 0);
  const samples = new Int16Array(total);
  const words = [];
  const voiced = [];
  const noise = rand.fork("noise");
  let at = 0;
  // Two tones whose RMS together is `level`: amplitude a for the first, a/2 for the second.
  const amplitude = level / Math.sqrt(0.5 + 0.125);
  for (const segment of segments) {
    const end = at + ms(segment.ms);
    if (segment.kind === "silence") {
      at = end;
      continue;
    }
    if (segment.kind === "pause") {
      for (let i = at; i < end; i++) samples[i] = noise.int(-room, room);
      at = end;
      continue;
    }
    voiced.push({ start: at, end });
    let t = at;
    while (t < end) {
      const wordLength = Math.min(ms(rand.int(180, 520)), end - t);
      const f1 = rand.int(110, 220);
      const f2 = rand.int(600, 1800);
      for (let i = 0; i < wordLength; i++) {
        const env = 0.5 - 0.5 * Math.cos((2 * Math.PI * i) / wordLength);
        const x = i / RATE;
        // The envelope's RMS is sqrt(3/8): scaled back so the word's RMS is `level`.
        const v = (env / Math.sqrt(0.375)) * amplitude * (Math.sin(2 * Math.PI * f1 * x) + 0.5 * Math.sin(2 * Math.PI * f2 * x));
        samples[t + i] = Math.max(-32_767, Math.min(32_767, Math.round(v + noise.int(-room, room))));
      }
      words.push({ start: t, end: t + wordLength });
      t += wordLength;
      const gap = Math.min(ms(rand.int(40, 90)), end - t);
      for (let i = 0; i < gap; i++) samples[t + i] = noise.int(-room, room);
      t += gap;
    }
    at = end;
  }
  return { samples, words, voiced };
}

/** A plan of phrases: speech of `speechMs` lo..hi with pauses of `pauseMs` lo..hi, for `totalMs`. */
export function phrases(rand, totalMs, { speechMs = [1_200, 4_500], pauseMs = [300, 1_300], longPause = 0 } = {}) {
  const segments = [{ kind: "pause", ms: 400 }];
  let at = 400;
  while (at < totalMs) {
    const s = Math.min(rand.int(speechMs[0], speechMs[1]), totalMs - at);
    segments.push({ kind: "speech", ms: s });
    at += s;
    if (at >= totalMs) break;
    const p = longPause > 0 && rand.chance(longPause) ? rand.int(1_500, 2_500) : rand.int(pauseMs[0], pauseMs[1]);
    segments.push({ kind: "pause", ms: Math.min(p, Math.max(0, totalMs - at)) });
    at += p;
  }
  return segments;
}

/** RMS and mean absolute level of samples. */
export function levels(samples) {
  let sq = 0;
  let abs = 0;
  for (const s of samples) {
    sq += s * s;
    abs += Math.abs(s);
  }
  const n = Math.max(1, samples.length);
  return { rms: Math.sqrt(sq / n), meanAbs: abs / n };
}

/**
 * Cuts that fall inside a word (more than `guardMs` from both of its ends), of the boundaries
 * given (global sample numbers).
 */
export function midWord(boundaries, words, guardMs = 20) {
  const guard = ms(guardMs);
  const inside = [];
  for (const b of boundaries) {
    if (words.some((w) => b > w.start + guard && b < w.end - guard)) inside.push(b);
  }
  return inside;
}

/** The SHA-256 the hub writes as `soundSha256`: samples as 16-bit little-endian, nothing else. */
export async function soundSha256(samples) {
  const bytes = new Uint8Array(samples.length * 2);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < samples.length; i++) view.setInt16(i * 2, samples[i], true);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
