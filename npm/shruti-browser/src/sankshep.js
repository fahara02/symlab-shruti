// Sankshep, the compressed path (off by default): a part may go to the hub as the packets Ison's
// capture worker encoded from it (the Opus codec, 16 kHz mono, 20 ms packets) instead of PCM. It
// is chosen per part, at the part's first sample, and only when three things hold: the option is
// on, the current session's welcome said `sankshep: true`, and Ison said at the capture's start
// that it can encode (its `sankshep` mark with `codec: "opus"`).
//
// A Sankshep part's samples are kept in the journal as PCM rows as they come (a crash loses
// nothing), but not sent live. At its cut the shared worker asks Ison's worker, over the capture
// port, to encode the whole part; the packets are kept in one sealed `sankshep` row beside the
// PCM rows, then the part's sound goes whole, then its cut. If Ison cannot encode (or is late) the
// part's PCM goes instead. A part is sent one way only: Sankshep while the hub takes it, else its
// PCM rows; never both. A hub that answers `sankshep not decoded` gets the part again as PCM.

/** The rule a hub says when it could not decode a Sankshep part. */
export const NOT_DECODED = "sankshep not decoded";
/** The wire id of the codec. */
export const CODEC = "opus";
const BACKLOG_MS_DEFAULT = 10_000;
const ENCODE_TIMEOUT_MS_DEFAULT = 5_000;
const WEAK_SENDS_OUT = 16;
const RECONNECT_WEAK_MS = 30_000;
const CHUNK_SAMPLES = 16_000;

/** The option as the worker uses it, or null when Sankshep is off. A host may only give data. */
export function sankshepSettings(value) {
  if (value === undefined || value === null || value === false) return null;
  if (value === true) return { backlogMs: BACKLOG_MS_DEFAULT, weakLink: true, force: null, encodeTimeoutMs: ENCODE_TIMEOUT_MS_DEFAULT };
  if (typeof value !== "object") throw new Error("sankshep must be false, true or an object");
  const backlogMs = value.backlogMs ?? BACKLOG_MS_DEFAULT;
  const encodeTimeoutMs = value.encodeTimeoutMs ?? ENCODE_TIMEOUT_MS_DEFAULT;
  if (!(Number.isSafeInteger(backlogMs) && backlogMs >= 0)) throw new Error("sankshep.backlogMs must be a whole number of ms");
  if (!(Number.isSafeInteger(encodeTimeoutMs) && encodeTimeoutMs > 0)) throw new Error("sankshep.encodeTimeoutMs must be positive");
  if (value.weakLink !== undefined && typeof value.weakLink !== "boolean") throw new Error("sankshep.weakLink must be true or false");
  if (value.force !== undefined && value.force !== null && value.force !== CODEC && value.force !== "pcm") {
    throw new Error('sankshep.force must be "opus" or "pcm"');
  }
  const out = { backlogMs, weakLink: value.weakLink !== false, force: value.force ?? null, encodeTimeoutMs };
  // A policy function only reaches a worker made in the same realm (tests, a host's own worker).
  if (typeof value.policy === "function") out.policy = value.policy;
  return out;
}

/** The policy Ison ships, the same here: "opus" on a weak link or a backlog this long, else "pcm". */
export function chooseCodec(view, limits = {}) {
  const backlogMs = limits.backlogMs ?? BACKLOG_MS_DEFAULT;
  return view.linkWeak || view.backlogMs >= backlogMs ? CODEC : "pcm";
}

/** What the policy sees of a dictation now. */
export function policyView(d) {
  const now = d.env.now();
  const recent = d.reconnectedAt != null && now - d.reconnectedAt < RECONNECT_WEAK_MS;
  let samples = 0;
  for (const [part, length] of d.partLengths ?? []) {
    if (d.pending.has(part)) samples += length;
    else d.partLengths.delete(part);
  }
  return { linkWeak: d.link !== "open" || d.out >= WEAK_SENDS_OUT || recent, backlogMs: Math.floor(samples / 16) };
}

/** Whether the hub may be sent Sankshep parts now. */
export function usable(d) {
  return Boolean(sankshepSettings(d.env.sankshep)) && d.sankshepHub === true && d.sankshepRefused !== true;
}

/** The codec of a part that starts now. */
export function partCodec(d, capture) {
  const settings = sankshepSettings(d.env.sankshep);
  if (!settings || !capture.sankshepReady || !capture.request || !usable(d)) return "pcm";
  if (settings.force) return settings.force;
  const view = policyView(d);
  if (!settings.weakLink) view.linkWeak = false;
  const codec = settings.policy ? settings.policy(view) : chooseCodec(view, settings);
  return codec === CODEC ? CODEC : "pcm";
}

/** Ison's `sankshep` mark: whether this capture can encode from now on. */
export function fromSankshepMark(d, capture, mark) {
  if (mark.codec === CODEC && mark.why !== "failed") capture.sankshepReady = true;
  else if (mark.why === "unsupported" || mark.why === "failed") capture.sankshepReady = false;
  for (const tabId of d.tabs.keys()) d.env.post(tabId, { t: "mark", dictationId: d.id, mark });
}

/** An `encoded` answer of Ison's worker: settles its request. */
export function fromEncoded(capture, event) {
  const waiting = capture.encodes?.get(event.id);
  if (!waiting) return;
  capture.encodes.delete(event.id);
  waiting(event);
}

/** Asks Ison's worker to encode a part; its `encoded` answer, or null when none comes in time. */
export function requestEncode(capture, atSample, pcm, timeoutMs) {
  if (!capture.request) return Promise.resolve(null);
  capture.encodes ??= new Map();
  capture.encodeId = (capture.encodeId ?? 0) + 1;
  const id = capture.encodeId;
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      capture.encodes.delete(id);
      resolve(null);
    }, timeoutMs);
    timer.unref?.();
    capture.encodes.set(id, (event) => {
      clearTimeout(timer);
      resolve(event);
    });
    const buffer = pcm.slice().buffer;
    try {
      capture.request({ type: "encode", id, atSample, codec: CODEC, pcm: buffer, samples: pcm.length }, [buffer]);
    } catch {
      clearTimeout(timer);
      capture.encodes.delete(id);
      resolve(null);
    }
  });
}

/** Tells Ison's worker the parts go as PCM again (it marks the switch); no answer comes. */
export function tellPcm(capture, atSample) {
  try {
    capture.request?.({ type: "encode", id: 0, atSample, codec: "pcm", samples: 0 });
  } catch {
    // the port is closed: nothing to tell
  }
}

/** Packets as one byte string: per packet a u16 little-endian length, then its bytes. */
export function packPackets(packets) {
  const total = packets.reduce((sum, p) => sum + 2 + p.byteLength, 0);
  const out = new Uint8Array(total);
  let at = 0;
  for (const packet of packets) {
    const bytes = packet instanceof Uint8Array ? packet : new Uint8Array(packet);
    out[at] = bytes.length & 0xff;
    out[at + 1] = bytes.length >> 8;
    out.set(bytes, at + 2);
    at += 2 + bytes.length;
  }
  return out;
}

/** The packets of `packPackets`, each its own Uint8Array. */
export function unpackPackets(bytes) {
  const packets = [];
  let at = 0;
  while (at + 2 <= bytes.length) {
    const length = bytes[at] | (bytes[at + 1] << 8);
    packets.push(bytes.slice(at + 2, at + 2 + length));
    at += 2 + length;
  }
  return packets;
}

function base64(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text);
}

/** The Sankshep sound command of a whole part. */
export function sankshepCommand(part, partStart, row) {
  return {
    kind: "sound", part, partStart, offset: 0, codec: CODEC, samples: row.samples, preSkip: row.preSkip,
    packets: row.packets.map((p) => base64(p instanceof Uint8Array ? p : new Uint8Array(p))),
  };
}

/** A refusal saying the hub could not decode. */
export function notDecoded(answer) {
  return answer?.kind === "refused" && answer.why?.rule === NOT_DECODED;
}

/** Sends a part's PCM, in chunks of a second, straight into the outbox. */
export function enqueuePcm(d, part, partStart, pcm) {
  for (let offset = 0; offset < pcm.length; offset += CHUNK_SAMPLES) {
    const chunk = pcm.subarray(offset, Math.min(pcm.length, offset + CHUNK_SAMPLES));
    d.enqueue((s) => s.sound({ part, partStart, offset, pcm: chunk }).then((a) => ({ ...a, part })));
  }
}

/**
 * Sends a Sankshep part's sound. Its PCM is kept in memory until the hub answers; a hub that
 * could not decode gets that PCM (or, after a restart, the journal's PCM rows) instead.
 */
export function enqueueSankshep(d, part, partStart, row, pcm = null) {
  const id = d.id;
  d.sankshepSent = (d.sankshepSent ?? 0) + 1;
  if (pcm) (d.sankshepPcm ??= new Map()).set(part, { partStart, pcm });
  d.enqueue((s) =>
    s.send(sankshepCommand(part, partStart, row)).then((answer) => {
      const kept = d.sankshepPcm?.get(part);
      d.sankshepPcm?.delete(part);
      if (notDecoded(answer) && id === d.id) {
        d.sankshepRefused = true;
        d.env.stats.sankshepRefused = (d.env.stats.sankshepRefused ?? 0) + 1;
        if (kept) enqueuePcm(d, part, kept.partStart, kept.pcm);
        else resendAsPcm(d, part).catch(() => {});
      }
      return { ...answer, part };
    }),
  );
}

/** Sends one part again from the journal as PCM (its cut too). */
async function resendAsPcm(d, part) {
  const journal = d.env.journal;
  if (!journal) return;
  const id = d.id;
  const rows = (await journal.from(id, part, 0)).filter((r) => r.part === part && r.kind !== "sankshep");
  if (id !== d.id) return;
  for (const row of rows) {
    if (row.kind === "sound") d.enqueue((s) => s.sound({ part, partStart: row.partStart, offset: row.offset, pcm: row.pcm }));
    else if (row.kind === "cut") d.sendCut(part, row.partStart, row.length, row.voiced, row.mark);
  }
}

/**
 * What a replay sends of kept rows: a part with a `sankshep` row goes as Sankshep when the hub
 * takes it (its PCM rows stay home), else as its PCM rows (its `sankshep` row stays home). Parts
 * a cut now in flight is sending, and the open Sankshep part, are left to their cut.
 */
export function chooseRows(d, rows) {
  const coded = new Set(rows.filter((r) => r.kind === "sankshep").map((r) => r.part));
  const inFlight = d.sankshepInFlight ?? new Set();
  // The open part, when it goes as Sankshep, is sent whole at its cut: none of its rows go now.
  const open = d.capture?.codec === CODEC ? d.capture.part : null;
  const asSankshep = usable(d);
  return rows.filter((r) => {
    if (inFlight.has(r.part) || r.part === open) return false;
    if (!coded.has(r.part)) return true;
    if (r.kind === "sankshep") return asSankshep;
    return r.kind !== "sound" || !asSankshep;
  });
}

/**
 * The cut of a Sankshep part. Its PCM is in the journal already; the part is encoded, kept as
 * packets, then sent whole and cut, with live sound held meanwhile so nothing overtakes it.
 */
export function cutSankshep(d, capture, cut, mark) {
  const { part, partStart, length, voiced } = cut;
  const pcm = joinPcm(capture.sankshepPcm ?? [], length);
  const atSample = capture.sankshepAt ?? 0;
  capture.sankshepPcm = [];
  d.pending.add(part);
  (d.partLengths ??= new Map()).set(part, length);
  d.keptChanged();
  d.env.stats.partsSent += 1;
  const id = d.id;
  const journal = d.env.journal;
  const kept = journal?.cut(id, part, partStart, length, voiced, mark) ?? Promise.resolve();
  const settings = sankshepSettings(d.env.sankshep);
  (d.sankshepInFlight ??= new Set()).add(part);
  const work = async () => {
    try {
      // A capture that ended has let Ison's worker go (it answers nothing after its end): the last
      // part at a stop goes as PCM at once.
      const timeoutMs = settings?.encodeTimeoutMs ?? ENCODE_TIMEOUT_MS_DEFAULT;
      const encoded = capture.ending ? null : await requestEncode(capture, atSample, pcm, timeoutMs);
      await kept.catch(() => {});
      if (id !== d.id) return;
      if (encoded?.codec === CODEC && usable(d) && Array.isArray(encoded.packets) && encoded.samples === length) {
        const row = { samples: encoded.samples, preSkip: encoded.preSkip ?? 0, packets: encoded.packets };
        await journal?.sankshep(id, part, partStart, row).catch(() => {});
        enqueueSankshep(d, part, partStart, row, pcm);
      } else {
        d.env.stats.sankshepFellBack = (d.env.stats.sankshepFellBack ?? 0) + 1;
        enqueuePcm(d, part, partStart, pcm);
      }
      d.sendCut(part, partStart, length, voiced, mark, kept);
    } finally {
      d.sankshepInFlight.delete(part);
    }
  };
  return d.resync(work).then(() => kept);
}

function joinPcm(chunks, length) {
  const out = new Int16Array(length);
  let at = 0;
  for (const chunk of chunks) {
    const take = Math.min(chunk.length, length - at);
    out.set(chunk.subarray(0, take), at);
    at += take;
    if (at >= length) break;
  }
  return out;
}

/**
 * A part's samples leave the look-back queue. At its first sample its codec is chosen; a
 * Sankshep part's samples are journaled and kept for its cut, never sent live. True when taken.
 */
export function takePartSound(d, capture, pcm) {
  if ((capture.sent ?? 0) === 0) {
    const before = capture.lastCodec ?? "pcm";
    capture.codec = partCodec(d, capture);
    capture.lastCodec = capture.codec;
    capture.sankshepPcm = [];
    capture.sankshepAt = capture.released ?? 0;
    if (before === CODEC && capture.codec !== CODEC) tellPcm(capture, capture.sankshepAt);
  }
  capture.released = (capture.released ?? 0) + pcm.length;
  if (capture.codec !== CODEC) return false;
  capture.sankshepPcm.push(pcm.slice());
  d.env.stats.partsSentSamples = (d.env.stats.partsSentSamples ?? 0) + pcm.length;
  d.env.journal?.sound(d.id, capture.part, capture.partStart, capture.sent ?? 0, pcm)?.catch?.(() => {});
  return true;
}
