// Maya's seeded generator. Everything a scenario draws (where a cut starts and how long it lasts,
// the recogniser's answers and delays, kill points, sound and its offsets) comes from one seed, so
// a failure printed as `seed=<n> scenario=<id>` runs again the same way.
//
// The generator is xoshiro128** (Blackman and Vigna, 2018): four 32-bit words of state, 32-bit
// output. Its state is filled from the seed by splitmix64 (Steele, Lea and Flood), the seeding the
// xoshiro authors recommend, so nearby seeds give unrelated streams. Each named purpose draws from
// its own stream (`fork(label)`), keyed by the seed and the label: a scenario that draws one more
// number for its sound does not move the cut, the recogniser or the kill points.

const MASK64 = (1n << 64n) - 1n;

/** splitmix64: the next state and output from a 64-bit state (BigInt). */
function splitmix64(state) {
  const next = (state + 0x9e3779b97f4a7c15n) & MASK64;
  let z = next;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & MASK64;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & MASK64;
  return { state: next, value: z ^ (z >> 31n) };
}

/** A 64-bit key of a label (FNV-1a over its UTF-8 bytes). */
function labelKey(label) {
  let hash = 0xcbf29ce484222325n;
  for (const byte of new TextEncoder().encode(label)) {
    hash ^= BigInt(byte);
    hash = (hash * 0x100000001b3n) & MASK64;
  }
  return hash;
}

const rotl = (x, k) => ((x << k) | (x >>> (32 - k))) >>> 0;

/**
 * A generator from a seed (a whole number, 0 to 2^32 - 1) and an optional label. Methods:
 * `next()` a float in [0, 1); `u32()`; `int(lo, hi)` both included; `chance(p)`; `pick(list)`;
 * `jitter(base, spread)` a whole number in base ± spread; `fork(label)` an independent stream.
 */
export function seeded(seed, label = "") {
  if (!Number.isSafeInteger(seed) || seed < 0 || seed > 0xffffffff) throw new RangeError("seed: a whole number from 0 to 4294967295");
  let state = (BigInt(seed) ^ labelKey(label)) & MASK64;
  const words = [];
  while (words.length < 4) {
    const step = splitmix64(state);
    state = step.state;
    words.push(Number(step.value & 0xffffffffn), Number((step.value >> 32n) & 0xffffffffn));
  }
  const s = new Uint32Array(words.slice(0, 4));
  if (s[0] === 0 && s[1] === 0 && s[2] === 0 && s[3] === 0) s[0] = 1;
  const u32 = () => {
    const result = Math.imul(rotl(Math.imul(s[1], 5) >>> 0, 7), 9) >>> 0;
    const t = (s[1] << 9) >>> 0;
    s[2] ^= s[0];
    s[3] ^= s[1];
    s[1] ^= s[2];
    s[0] ^= s[3];
    s[2] ^= t;
    s[3] = rotl(s[3], 11);
    return result;
  };
  const next = () => u32() / 4294967296;
  const int = (lo, hi) => {
    if (!(Number.isSafeInteger(lo) && Number.isSafeInteger(hi) && hi >= lo)) throw new RangeError(`int(${lo}, ${hi})`);
    return lo + Math.floor(next() * (hi - lo + 1));
  };
  return {
    seed,
    label,
    u32,
    next,
    int,
    chance: (p) => next() < p,
    pick: (list) => list[int(0, list.length - 1)],
    jitter: (base, spread) => base + int(-spread, spread),
    fork: (sub) => seeded(seed, `${label}/${sub}`),
  };
}

/** The seed of the n-th run of a scenario (S5 runs ten times): its own, unrelated to the next. */
export function runSeed(seed, scenario, run) {
  return Number(splitmix64((BigInt(seed) ^ labelKey(`${scenario}#${run}`)) & MASK64).value & 0xffffffffn);
}
