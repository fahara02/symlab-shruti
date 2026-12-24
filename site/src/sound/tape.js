/**
 * The page's own copy of the sound, for playing back what was said. It is kept in this tab only, on the dictation's
 * clock, for the last few minutes; it is never sent anywhere, and it is dropped when the dictation ends or a new one
 * starts. The engine keeps no recording of its own: this tape belongs to the page.
 */

const RATE = 16_000;

export class Tape {
  /** @param {number} keepSeconds how much sound the tape holds at most */
  constructor(keepSeconds = 300) {
    this.capacity = RATE * keepSeconds;
    this.samples = new Int16Array(this.capacity);
    /** The clock position one past the newest sample written. */
    this.end = 0;
  }

  /** Writes frames at their place on the clock; older sound beyond the capacity is overwritten. */
  write(pcm, at) {
    if (!Number.isInteger(at) || at < 0) return;
    for (let index = 0; index < pcm.length; index++) this.samples[(at + index) % this.capacity] = pcm[index];
    this.end = Math.max(this.end, at + pcm.length);
  }

  /** The sound from `from` to `to` on the clock, or undefined when the tape no longer holds all of it. */
  read(from, to) {
    if (!(to > from) || from < 0 || to > this.end || from < this.end - this.capacity) return undefined;
    const out = new Int16Array(to - from);
    for (let index = 0; index < out.length; index++) out[index] = this.samples[(from + index) % this.capacity];
    return out;
  }

  clear() {
    this.samples.fill(0);
    this.end = 0;
  }
}

let context;

/** Plays 16 kHz samples through the speakers. */
export async function play(pcm) {
  context ??= new AudioContext();
  if (context.state === "suspended") await context.resume();
  const buffer = context.createBuffer(1, pcm.length, RATE);
  const channel = buffer.getChannelData(0);
  for (let index = 0; index < pcm.length; index++) channel[index] = pcm[index] / 32768;
  const source = context.createBufferSource();
  source.buffer = buffer;
  source.connect(context.destination);
  source.start();
  return new Promise((resolve) => source.addEventListener("ended", resolve, { once: true }));
}
