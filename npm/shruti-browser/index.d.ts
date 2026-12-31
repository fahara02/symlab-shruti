// Types of @fhr-den/symlab-shruti-browser: one Shruti session per dictation for every tab of a
// browser profile, with the microphone owned by exactly one tab, sound kept on the device until
// the hub has it, and the cut made by a fixed policy (or by the hub). DRAFT for review.
//
// The page never touches sound: the speaking tab hands Ison's `sink` port to the shared worker,
// which cuts, keeps and sends. Messages to and from the hub are those of
// @fhr-den/symlab-shruti-client (docs/protocol.md).

import type {
  Command,
  Hello,
  Role,
  ServerMessage,
  Speakers,
  Transport,
} from "@fhr-den/symlab-shruti-client";

export type {
  SpeakerPerson,
  Speakers,
  SpeakersMessage,
  SpeakerTurn,
} from "@fhr-den/symlab-shruti-client";

export type { Command, Role, ServerMessage, Transport };

/** A token and how long it lives. The package asks again at half its life. */
export interface IssuedToken {
  token: string;
  /** Milliseconds from now until the token stops working. */
  expiresInMs: number;
}

/**
 * Where sound is cut into parts. "engine": the hub cuts with its own speech detector (a profile
 * with `cut = "engine"`) and the worker only streams frames with their offsets. A policy: the
 * worker cuts, with the same detector as the hub, so a part is cut the same either way.
 */
export type Cutting = "engine" | CutPolicy;

/** A client-side cut policy. Every value in milliseconds; each has a bound, checked at start. */
export interface CutPolicy {
  /** No part ends before this, whatever the pauses (except at stop). */
  minPartMs: number;
  /** A pause this long ends a part once it is past `softMaxMs`. */
  breathMs: number;
  /** A pause this long ends a part once it is past `minPartMs`. */
  longPauseMs: number;
  /** Past this, the next breath ends the part. */
  softMaxMs: number;
  /** A part is cut here even mid-word; the profile's longest part bounds it. */
  hardMaxMs: number;
  /** Past `softMaxMs` the pause that ends a part shrinks from `breathMs` to this (default 200). */
  gapMs?: number;
  /**
   * A part that reaches `hardMaxMs` is cut instead at the end of the quietest 20 ms frame within
   * this much before it (the earliest of equals); the frames after it begin the next part. 0 (the
   * default): cut at `hardMaxMs`. At most 1000 and at most `hardMaxMs - minPartMs`.
   */
  lookBackMs?: number;
  /**
   * The look-back passes over frames that end less than this before `hardMaxMs`, so a quiet last
   * frame does not leave the cut at the hard limit (default 60, at most 1000). When it leaves no
   * frame (it is at least `lookBackMs`) every frame of the look-back is searched, as with 0.
   */
  lookBackMarginMs?: number;
  /**
   * When a cut is `voiced`, and whether silence is merged. Every cut gives `voicedFrames` (its
   * 20 ms frames judged a voice) and `frames` under either rule, so a host can measure first.
   * - "any" (the default): voiced when any one frame was a voice; silence is cut like speech.
   * - "share": voiced when speech-like, `voicedFrames * 20 >= frames` (one frame in twenty, as
   *   the hub). While the open part is not speech-like it is not cut at a pause: it grows until a
   *   voice starts or until `hardMaxMs`, and such a part is cut with `why: "silence"`.
   */
  voicedRule?: "any" | "share";
  /**
   * Under `voicedRule: "share"`: when a voice starts after at least `minPartMs` of a part that is
   * not speech-like, the part is cut this much before the voice (whole 20 ms frames), so the
   * speech part begins slightly before it (default 100, at most 500 and at most `minPartMs - 20`).
   */
  leadInMs?: number;
}

/**
 * How much sound the device may keep while the hub does not have it yet (Sanchay, the device
 * journal). Each recording's rows are sealed with AES-GCM under the recording's own key, a fresh
 * nonce per row; each recording key is kept wrapped by the person's wrapping key on this device:
 * a non-extractable CryptoKey made at first use and stored in IndexedDB, bound to `owner`.
 */
export interface JournalLimits {
  /**
   * The signed-in person the rows belong to (the app's person id). Another person on the same
   * device gets another wrapping key and can never read, send or purge these rows.
   */
  owner: string;
  /**
   * Optional: the host key of the first row format (1.1.0-rc.7 and before), used only to read rows
   * an older version sealed under it; they are sent and deleted, never sealed again. Without it
   * such rows are reported as `keyLost`.
   */
  key?: () => Promise<CryptoKey>;
  /** Tell the hub of parts lost on the device (`lostOnDevice`); default true. Needs a hub that knows it. */
  reportLost?: boolean;
  /**
   * Bytes of kept sound over all dictations; past it, the oldest dictation's rows go first, with
   * a report. Default none: the quota governs and no unconfirmed row is dropped.
   */
  bytesMax?: number | null;
  /** Rows older than this are dropped, with a report. Default none: nothing unconfirmed ages out. */
  ageMaxMs?: number | null;
  /** The IndexedDB database name; one per app. */
  name?: string;
}

export interface BrowserOptions {
  /** The hub. */
  url: string;
  transport?: Transport;
  /**
   * A token for one dictation (or, with no id, for `open`). Called at attach, at half each token's
   * life, and after a refusal that a new token may pass. Tokens may be scoped to a tenant: one
   * person in two practices gets two.
   */
  getToken?: (dictationId?: string) => Promise<IssuedToken>;
  /** Where the app serves the package's worker file (default: beside the package). */
  workerUrl?: string | URL;
  /** `false`: keep nothing on the device (a profile with `keepsSound` refuses this). */
  journal?: JournalLimits | false;
  cutting: Cutting;
  /** Rows dropped from the device journal: never silent. */
  onDropped?: (dropped: Dropped) => void;
  /** The device's room for kept sound (soft and hard caps, how often it is asked). */
  quota?: QuotaOptions;
  /**
   * Nadi, the telemetry (docs/nadi.md); each off by default and needing a hub that knows it.
   * `traceparent`: a W3C traceparent per dictation in its hellos. `stats`: the speaker reports
   * its device's measurements (`stats`) every 30 s and at stop.
   */
  nadi?: { traceparent?: boolean; stats?: boolean };
  /** Sanchay's states and reports: lost keys, evicted rows, quota states, ephemeral storage. */
  onJournal?: (event: SanchayEvent) => void;
  /**
   * A dictation ended before the hub had all its sound (`gone`: no tab for its resume time). Make
   * one for the same target and return its id: the kept parts are sent there, numbered from 0.
   * Return nothing to end it; its sound stays on the device until its age, reported.
   */
  onGone?: (dictationId: string) => Promise<string | undefined>;
  /** How the journal's storage stands: asked at start, and told again when a write fails. */
  onStorage?: (status: StorageStatus) => void;
  /** A speaker whose sound stops coming this long is treated as gone (default 3000). */
  speakerSilentMs?: number;
  /**
   * When another device takes the speaker over, this one first sends the rest of its sound (the
   * hub's `handingOver`), and comes back later with what it could not send (default true). Needs a
   * hub of this release: set false while older hubs are in use (they refuse `handsOver`).
   */
  handOver?: boolean;
  /**
   * The first part after a device change, a lost microphone or a gap (Ison 1.4's marks) says why
   * in `segment` on its cut or discard (default true). Needs a hub of this release: set false
   * while older hubs are in use (they refuse `segment`). The parts are cut at the marks, and a
   * gap's samples are reported missing, either way.
   */
  segmentMarks?: boolean;
  /**
   * Every discard says its part's `partStart`, `length` and `why` (default true). Hubs before
   * 1.1.0-rc.8 refuse them: set false while they are in use, and a discard says its part only.
   */
  discardRanges?: boolean;
  /** No sound shed while Ison's buffers climb: past this many out, live previews stop first. */
  shedPreviewsAtBuffers?: number;
  /**
   * Sankshep, the compressed path (default false: every part goes as PCM). Gated: keep it off
   * until the quality gate passed (docs/sankshep.md). On, a part may go to the hub as Opus packets
   * that Ison's capture worker encoded from it, chosen per part at its start, only while the hub's
   * welcome says `sankshep: true` and Ison (started with `sankshep: true`) said it can encode.
   */
  sankshep?: boolean | SankshepOptions;
}

/**
 * When a part goes as Sankshep. The default policy (Ison's `chooseCodec`): on a weak link (the
 * link is down, 16 or more sends are out, or it came back within 30 s) or when the parts the hub
 * has not finished hold `backlogMs` of sound or more. A part's PCM is kept on the device either
 * way, so a hub that cannot decode it gets the PCM, and nothing is lost.
 */
export interface SankshepOptions {
  /** Unfinished sound, in ms, from which parts go as Sankshep (default 10000). */
  backlogMs?: number;
  /** A weak link turns Sankshep on (default true). */
  weakLink?: boolean;
  /** Every part one way, whatever the link: for tests and measurements. */
  force?: "opus" | "pcm";
  /** How long the worker waits for Ison to encode a part before it sends the PCM (default 5000). */
  encodeTimeoutMs?: number;
}

/**
 * The device journal's storage. `notPersisted`: the browser may evict it under pressure; `low`:
 * over 80% of the quota used; `writeFailed`: a write was refused (`code` "quota" when out of room).
 */
export interface StorageStatus {
  risk: "none" | "notPersisted" | "low" | "writeFailed" | "unknown";
  persisted?: boolean;
  usageBytes?: number;
  quotaBytes?: number;
  code?: string;
}

/**
 * The room for kept sound. The soft cap is the lower of `softRatio` of the browser's quota
 * (default 0.7) and `softBytes`; the hard cap is `hardBytes` (default 0.9 of the quota). The
 * quota is asked every `everyMs` (default 30000) and before each new recording. Kept rows the hub
 * has not confirmed are never evicted to make room.
 */
export interface QuotaOptions {
  softRatio?: number;
  softBytes?: number;
  hardBytes?: number;
  everyMs?: number;
}

/** The quota as it stands, told with each quota state. */
export interface QuotaStatus {
  usageBytes: number;
  quotaBytes: number;
  softCapBytes: number | null;
  hardCapBytes: number | null;
  /** What `navigator.storage.persist()` answered at first use (null: unknown). */
  persisted: boolean | null;
}

/** A recording whose kept rows no key opens any more (site data cleared, a profile reset). */
export interface KeyLost {
  dictationId: string;
  parts: number;
  bytes: number;
  why: "keyLost";
}

/** Recordings whose rows the browser evicted, found against Sanchay's marker at the next start. */
export interface Evicted {
  /** The whole database was gone (a fresh one opened). */
  whole: boolean;
  dictations: Array<{ dictationId: string; sinceMs: number }>;
}

/**
 * What Sanchay tells the app, each once per change. `keyLost`: told once, and to the hub
 * (`lostOnDevice`); the unreadable rows go after. `evicted`: told once. `quotaLow`: the soft cap
 * is reached (warn; a new recording is refused). `quotaFull`: the hard cap is reached; every
 * capture pauses at its exact sample, nothing dropped, until room frees (`quotaOk` or `quotaLow`
 * with `was: "quotaFull"`). `ephemeralStorage`: storage that will not outlive the session (a
 * private window, say); everything still works.
 */
export type SanchayEvent =
  | ({ kind: "keyLost" } & KeyLost)
  | ({ kind: "evicted" } & Evicted)
  | ({ kind: "quotaLow" | "quotaFull" | "quotaOk"; was: "ok" | "quotaLow" | "quotaFull" } & QuotaStatus)
  | ({ kind: "ephemeralStorage"; reason: "persistDeniedSmallQuota" } & QuotaStatus);

/** The detail of an `unsentKept` refusal of `signOut()`: what is not sent yet. */
export interface UnsentKept {
  dictations: number;
  parts: number;
  bytes: number;
}

/** Why the device journal dropped a dictation's kept sound. */
export interface Dropped {
  dictationId: string;
  reason: "gone" | "refused" | "revoked" | "age" | "room" | "purged" | "ownerPurged" | "discarded";
  parts: number;
  bytes: number;
}

/** A dictation with sound on this device the hub has not acknowledged. */
export interface KeptDictation {
  dictationId: string;
  parts: number;
  bytes: number;
  oldestAtMs: number;
}

/** Which input device a track reads, as far as the browser says (empty strings when it does not). */
export interface CaptureDevice {
  deviceId: string;
  groupId: string;
  label: string;
}

/**
 * A mark of Ison (1.4 on): a typed event at a sample of the capture. deviceChange, micLost and
 * gap end a capture segment: the open part is cut there and the next part says why (`segment`);
 * a gap's samples are reported missing. processingForced shows in the speaking state. Hints are
 * for the person recording only.
 */
export type CaptureMark =
  | { type: "deviceChange"; atSample: number; segment: number; from: CaptureDevice; to: CaptureDevice; sampleRate: number }
  | { type: "micLost"; atSample: number; segment: number; why: "muted" | "ended" | "deviceLost" | "suspended" | "interrupted" }
  | { type: "gap"; atSample: number; segment: number; samples: number; why: "dropped" | "drift" }
  | {
      type: "processing";
      atSample: number;
      echoCancellation: boolean | null;
      noiseSuppression: boolean | null;
      autoGainControl: boolean | null;
    }
  | { type: "processingForced"; atSample: number; which: "echoCancellation" | "noiseSuppression" | "autoGainControl" }
  | { type: "hint"; atSample: number; kind: "clipping" | "tooQuiet" | "noWakeLock" }
  /** Ison 1.5 with `sankshep`: whether it can encode parts (Opus) from here on, and why. */
  | { type: "sankshep"; atSample: number; codec: "opus" | "pcm"; why: "available" | "unsupported" | "switched" | "failed" };

/**
 * What this tab is in a dictation. A tab that cannot speak always says why; none is ever left
 * silently doing nothing.
 */
export type TabState =
  | { kind: "connecting"; attempt: number }
  /**
   * `heardAtMs`: the last voiced frame (performance.now() of the worker), for "we can hear you".
   * With Ison 1.4: `micLost`, why the microphone went away, until its sound comes again;
   * `processingForced`, voice processing the browser turned on that the profile turned off.
   */
  | {
      kind: "speaking";
      part: number;
      offset: number;
      heardAtMs: number | null;
      micLost?: string;
      processingForced?: ("echoCancellation" | "noiseSuppression" | "autoGainControl")[];
    }
  /** Paused by any of the person's tabs; the microphone is stopped at this sample. */
  | { kind: "paused"; part: number; offset: number }
  | { kind: "editing" }
  | { kind: "viewing" }
  /** Another tab or window holds this dictation's speaker. */
  | { kind: "speakerElsewhere" }
  /** The device's one microphone is with another dictation (in this tab or another). */
  | { kind: "micElsewhere"; dictationId: string }
  /** The microphone cannot be used here, as the app reported (`handle.micFailed`); every tab shows it. */
  | { kind: "micFailed"; code: string }
  /** The speaking tab closed or crashed: the dictation paused at this sample; any tab may take over. */
  | { kind: "speakerGone"; part: number; offset: number }
  /** This tab spoke, and another took over ("Use it here" there). */
  | { kind: "replaced" }
  /**
   * The device's room for kept sound is full (the hard cap): the capture paused at this sample,
   * nothing dropped. When room frees the speaking tab hears `onResumeWanted` and the state is
   * `paused`.
   */
  | { kind: "quotaFull"; part: number; offset: number }
  /** Offline: sound is kept on the device and sent when the hub is back. */
  | { kind: "offline"; keptParts: number }
  /** The session ended for good. `revoked` and `gone` also drop the device's rows. */
  | {
      kind: "ended";
      reason: "left" | "revoked" | "gone" | "refused" | "journalFailed" | "soundStopped";
      /** The host's own reason for a revoke (for example consent withdrawn), or the refusal. */
      detail?: string;
      /** For `soundStopped` (capture could not go on without dropping sound): where the sound ends. */
      part?: number;
      offset?: number;
    };

/** Where a part a re-home moved was first cut: the dictation and its part there. */
export interface RehomedFrom {
  dictationId: string;
  part: number;
}

/**
 * What the hub adds to a phrase event (`event.phrase`) besides the engine's fields, each only
 * when known; the committer's pull (`GET /v1/admin/commits`) carries the same.
 */
export interface PhraseMarks {
  /** The host label the part was cut with (`label()`). */
  label?: string;
  /** When the part's first sample was said, in milliseconds since the epoch, as the device measured it. */
  saidAtMs?: number;
  /**
   * The part was moved by a re-home: where it was first cut. Its sound may have been heard there
   * already, its phrase lost when that dictation ended. After two re-homes it still names the
   * first dictation, so every copy of the part names the same place.
   */
  rehomedFrom?: RehomedFrom;
  /**
   * Lowercase hex SHA-256 of the part's samples as the hub heard them: 16-bit little-endian
   * mono samples in order, two bytes each, no WAV header. The same samples give the same digest
   * in any dictation.
   */
  soundSha256?: string;
}

/** Why the client dropped a part on the device instead of sending it to be heard. */
export type DiscardWhy = "silent" | "short";

/**
 * What the hub adds to a `discarded` event (`{ kind: "discarded", part, ... }`), each only when
 * the discard said it; the committer's pull carries the same. shruti-browser says all three on
 * every discard, so a host sees where every sample went: phrases, notHeard, discarded ranges and
 * missing parts cover a dictation's samples, part after part, with no gap and no overlap.
 */
export interface DiscardedMarks {
  /** The part's first sample on the dictation's clock. */
  partStart?: number;
  /** The part's samples (above 0). */
  length?: number;
  /**
   * `"silent"`: the cutter judged it silent under `voicedRule: "share"`; `"short"`: a tail too
   * short to hold words.
   */
  why?: DiscardWhy;
}

/** One dictation as this tab sees it. */
export interface DictationHandle {
  readonly dictationId: string;
  readonly role: Role;
  state(): TabState;
  onState(listener: (state: TabState) => void): () => void;
  /**
   * Every hub message for the dictation: events, snapshots, live words, readiness, notes. A
   * phrase event's `phrase` also carries the hub's {@link PhraseMarks}, and a `discarded` event
   * the part's {@link DiscardedMarks}.
   */
  onMessage(listener: (message: ServerMessage) => void): () => void;
  /**
   * Who spoke each part's words, when the hub has speakers on (`[kantha]`): a part's
   * {@link Speakers} after its phrase (from your `label`s, the recognisers' own speaker turns
   * and Kantha's sidecar, a label winning), later or not at all; a phrase never waits for them.
   * Map a speaker to a person through its `role` (your label) or `enrolled` id. Each also comes
   * to `onMessage` as `{ kind: "speakers", speakers }`.
   */
  onSpeakers(listener: (speakers: Speakers) => void): () => void;
  /**
   * The last speakers of each part this tab knows, by part: those the worker held when this tab
   * attached, and every one since.
   */
  speakers(): Speakers[];
  /**
   * Start speaking here with Ison's sink port (`startCapture({ sink })`). `source` names the capture
   * source: "mic" (default; one per device), "mic:<deviceId>" for another microphone, "remote" for
   * a remote party's track, captured beside the microphone. Resolves once this tab
   * holds the microphone lock; when another tab holds it, rejects with `speakerElsewhere` and
   * changes nothing (call `takeOver` for "Use it here").
   */
  speak(sink: MessagePort, options?: { source?: string; stop?: () => void }): Promise<void>;
  /**
   * The worker stopped taking this tab's sound (replaced, paused, gone, failed, stopped). The
   * `stop` given to `speak` is called first, so pass `() => capture.stop()` and Ison lets go of
   * the microphone at once.
   */
  onCaptureStopped(listener: (why: string) => void): () => void;
  /**
   * "Use it here": the speaker moves to this tab, and the device's microphone to this dictation.
   * The old speaker is closed as `replaced`; a dictation that held the microphone pauses at its
   * exact sample.
   */
  takeOver(sink: MessagePort, options?: { source?: string; stop?: () => void }): Promise<void>;
  /**
   * A host-defined label from now on (1 to 32 letters, digits, - or _; who speaks, say): the open
   * part is cut where it stands and the parts after it carry the label, echoed in their phrases.
   * Every cut also carries `saidAtMs`, when its first sample was said, and the cut of a part a
   * re-home moved carries `rehomedFrom`. `null` clears the label.
   */
  label(label: string | null): Promise<void>;
  /** Resolves once the open part is cut AND kept in the device journal; `synced` is separate. */
  stopSpeaking(): Promise<void>;
  /**
   * Pause or go on from any tab of the person: the speaking tab's capture stops at once (the
   * worker stops taking frames and tells it), then the hub is told. An editor may do it when the
   * profile allows (`editorMayPause`).
   */
  pause(): Promise<void>;
  unpause(): Promise<void>;
  /** The level (0 to 1) and voice of the sound, about ten times a second, while speaking. */
  onLevel(listener: (level: number, voiced: boolean) => void): () => void;
  /**
   * Ison's marks of the speaking capture, as Ison sent them (Ison 1.4 on; 1.3 sends none). A
   * hint is for the person recording and never cuts; the others are accounted for in the parts.
   */
  onCaptureMark(listener: (mark: CaptureMark) => void): () => void;
  /** The app could not get the microphone here: every tab of the dictation shows it. */
  micFailed(code: string): void;
  /**
   * A recording sent like live sound: cut, kept and sent the same way, resumed after a reload.
   * Decode it on the page first (`decodeToPcm16`, since workers cannot decode m4a or mp4); the
   * samples are handed to the worker without a copy. Needs the speaker.
   */
  feed(pcm: Int16Array, options?: { language?: string }): Promise<void>;
  /** A person's command (language, focus, undo, answer, edited); resolves with the answer. */
  send(command: Command): Promise<ServerMessage>;
  /** Resolves when every command and part sent so far is acknowledged (the hub's sync). */
  synced(): Promise<void>;
  /** This tab leaves; the dictation goes on for the other tabs. */
  leave(): Promise<void>;
}

/** This tab's door to the shared worker. */
export interface ShrutiBrowser {
  /** A new dictation from a profile; this tab asks for `role`. */
  open(profile: string, role: Role, options?: { onBehalfOf?: string }): Promise<DictationHandle>;
  /** A dictation already there, by its id (shared by the app between its own tabs). */
  attach(dictationId: string, role: Role, options?: { onBehalfOf?: string }): Promise<DictationHandle>;
  /** Dictations with sound kept on this device, for this owner (default: the signed-in one). */
  kept(options?: { owner?: string }): Promise<KeptDictation[]>;
  /** Drop one dictation's kept sound now (consent withdrawn by the app's own decision). */
  purge(dictationId: string): Promise<Dropped>;
  /** Drop every row of an owner (sign-out). */
  purgeOwner(owner: string): Promise<Dropped[]>;
  /**
   * The signed-in person signs out on this device: their wrapping key is deleted only once every
   * row of theirs is confirmed sent; otherwise refused with `unsentKept` (`error.detail`:
   * {@link UnsentKept}). `discard: true` deletes their rows now (reported as `discarded`), then
   * the key.
   */
  signOut(options?: { discard?: boolean }): Promise<{ dropped: Dropped[] }>;
  /**
   * New recordings use a new wrapping key from now on; rows sealed before stay readable until
   * sent, then go with the old key. Nothing is sealed again.
   */
  rotateKey(): Promise<{ rotatedAtMs: number }>;
  /** The quota's state now (null without a journal or where the browser gives no estimate). */
  storageState(): Promise<({ state: "ok" | "quotaLow" | "quotaFull" } & QuotaStatus) | null>;
  /** The dictations the worker holds, with each one's state for this tab ("Listening" chips). */
  dictations(): Promise<Array<{ dictationId: string; role: Role; state: TabState }>>;
  onDictations(listener: (list: Array<{ dictationId: string; role: Role; state: TabState }>) => void): () => void;
  /** Counters, never content: for support panels and logs. */
  stats(): Promise<BrowserStats>;
  close(): Promise<void>;
}

/** Counters without sound or text. */
export interface BrowserStats {
  partsSent: number;
  partsKept: number;
  partsResent: number;
  partsDropped: number;
  bytesKept: number;
  lastAckAtMs: number | null;
  reconnects: number;
  /** Dictations whose kept sound moved to the host's new one after `gone`. */
  rehomes: number;
  /** Errors in the worker's own handling of sound (never sound or text). */
  workerErrors: number;
  previewsShed: number;
  /** Ison's marks taken (1.4 on), once the first comes. */
  marks?: number;
  /** Marks that ended a segment somewhere other than after its last sample (Ison never does). */
  markSkew?: number;
  /** Samples Ison's gap marks said were lost, reported to the hub as missing parts. */
  gapSamples?: number;
}

/** What the browser lets this page do with a microphone, before anyone speaks. */
export declare function micReadiness(): Promise<"granted" | "prompt" | "denied" | "unavailable">;

/** Decodes a recording (m4a, mp4, ogg, wav …) to mono 16 kHz samples, on the page. */
export declare function decodeToPcm16(file: Blob): Promise<Int16Array>;

/** Why a call was refused. */
export type BrowserErrorCode =
  | "INVALID_OPTIONS"
  | "NO_WORKER" // neither SharedWorker nor Worker with Web Locks
  | "NO_LOCKS" // Web Locks missing: one speaker per profile cannot be promised
  | "speakerElsewhere"
  | "micElsewhere"
  | "wrongOwner"
  | "notSpeaker"
  | "ended"
  | "journalFailed"
  | "unsentKept" // signOut() while rows are not sent: `detail` is UnsentKept
  | "quotaFull"; // a new recording at the soft cap, or any at the hard cap: `detail` is QuotaStatus

export declare class ShrutiBrowserError extends Error {
  readonly code: BrowserErrorCode;
  /** For `unsentKept`, {@link UnsentKept}; for `quotaFull`, {@link QuotaStatus}. */
  readonly detail?: UnsentKept | QuotaStatus;
}

export declare function openShrutiBrowser(options: BrowserOptions): Promise<ShrutiBrowser>;

/** The same detector and cut policy the worker and the hub use, for tests and tools. */
export declare function checkCutPolicy(policy: CutPolicy): string[];

/** Unused import guard for type-only re-exports. */
export type _Hello = Hello;
