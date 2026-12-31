// Types of @fhr-den/symlab-shruti-client. The messages have the JSON shapes of docs/protocol.md
// and docs/javascript.md; they are typed loosely here on purpose, so a newer server's additions
// do not break a client.

/** How the client talks to the server. */
export type Transport = "ws" | "sse" | "poll";

/** A role in a dictation. */
export type Role = "speaker" | "editor" | "viewer";

/**
 * The first message of a session. `onBehalfOf` names the person a service acts for; only a token
 * allowed to delegate may send it. The client keeps it when it attaches again after a drop.
 */
export type Hello =
  | {
      kind: "open";
      profile: string;
      role: Role;
      onBehalfOf?: string;
      /** This speaker hands over when another takes it over (`handingOver`; a hub of this release). */
      handsOver?: boolean;
    }
  | {
      kind: "attach";
      dictationId: string;
      role: Role;
      receivedSeq?: number;
      onBehalfOf?: string;
      /** Take the speaker from a speaker who is there (a 1.1 hub, when its `takeover` allows). */
      takeOver?: boolean;
      /** The lease a welcome gave this speaker: resumes it (the client sends it on reconnects). */
      lease?: string;
      /** This speaker hands over when another takes it over (sent again on reconnects). */
      handsOver?: boolean;
    };

/** A command a client sends (`cut`, `focus`, `answer`, `stop` …), without sound. */
export interface Command {
  kind: string;
  [key: string]: unknown;
}

/** One frame of sound: mono signed 16-bit samples at the profile's rate. */
export interface SoundFrame {
  part: number;
  partStart: number;
  offset: number;
  pcm: Int16Array;
}

/**
 * A message of the hub: welcome, event, snapshot, live, note, failure, readiness, speakers
 * ({@link SpeakersMessage}), closed …
 */
export interface ServerMessage {
  kind: string;
  [key: string]: unknown;
}

/** A run of parts, both included. */
export interface PartRun {
  first: number;
  last: number;
}

/**
 * What stands between the dictation and its signature, as the core works it out
 * (`Dictation::readiness`). The hub sends it as `{ kind: "readiness", readiness }` when a session
 * begins and whenever it changes. Show it; never work it out in the page.
 */
export interface Readiness {
  /** Nothing doubtful is left: every list below is empty but `instructions`. */
  ready: boolean;
  /** The dictation broke a rule of its own and takes nothing more. */
  broken: boolean;
  /** Open questions. */
  questions: number[];
  /** The engine's items shown to be confirmed. */
  toConfirm: number[];
  /** Live words no item and no question holds, as spans. */
  notPlaced: { source: { kind: string; [key: string]: unknown }; words: { start: number; end: number } }[];
  /** The engine's items shown as not placed. */
  shownNotPlaced: number[];
  /** Items of words said to steer the dictation; they keep nothing from being ready. */
  instructions: number[];
  /** Parts whose sound came and could not be heard (too short, empty answer, all failed …). */
  notHeard: number[];
  /** Runs of parts that never arrived. */
  missing: PartRun[];
  /** Parts being heard, or heard and waiting for their turn. */
  beingHeard: number[];
  /** Parts not written yet that the dictation awaits; `null`: none. */
  awaited: PartRun | null;
}

/**
 * Words of one speaker in a row: `fromWord` to `toWord` (both included) of the part's phrase,
 * its words parted by spaces.
 */
export interface SpeakerTurn {
  fromWord: number;
  toWord: number;
  /** The speaker: a number for this dictation from 1, never reused, never changed. */
  speaker: number;
  /** How sure the evidence was, in thousandths; `null` when it did not say. */
  confidence: number | null;
}

/**
 * What is known of a speaker: the role a host label gave it (your own `label`), and the enrolled
 * id its voice matched. Map a speaker to a person through these, never through the hub.
 */
export interface SpeakerPerson {
  speaker: number;
  role: string | null;
  enrolled: string | null;
}

/**
 * Who spoke the words of a part (`[kantha]` on the hub): from the host's labels, the
 * recognisers' own speaker turns and Kantha's sidecar, a host label winning. It comes after the
 * part's phrase, later or not at all, never holding the phrase back; it is not numbered and not
 * journalled, and a session that attaches gets the last of each part again after its events.
 */
export interface Speakers {
  part: number;
  /** The speaker of most of the part; `null` when nothing says. */
  speaker: number | null;
  /** Runs of the phrase's words; a word in no run takes `speaker`. Empty without word times. */
  turns: SpeakerTurn[];
  /** Every speaker of the dictation known so far, by number. */
  people: SpeakerPerson[];
}

/** `{ kind: "speakers", speakers }`. */
export interface SpeakersMessage {
  kind: "speakers";
  speakers: Speakers;
}

/** The most parts whose speakers a session keeps (`Session.speakers`), as the hub does. */
export const SPEAKERS_PARTS_MAX: number;

/** The core's answer to a command: `{ kind: "taken" }`, `{ kind: "refused", why }` … */
export interface Answer {
  kind: string;
  [key: string]: unknown;
}

/** What `connect` needs. */
export interface ConnectOptions {
  /** The server's base URL, such as `http://127.0.0.1:7700`. */
  url: string;
  /**
   * A bearer token; not needed for a server that lets this computer in. A function is asked again
   * before every connection, so a short-lived token is renewed on each reconnect.
   */
  token?: string | (() => string | undefined | Promise<string | undefined>);
  /** `"ws"` (the default), `"sse"` or `"poll"`. */
  transport?: Transport;
  /** Open a new dictation or attach to one. */
  hello: Hello;
  /** Every message of the hub, events once each and in order, also across reconnections. */
  onMessage?: (message: ServerMessage) => void;
  /**
   * `connecting`, `open` (the server answered: a welcome, or the stream's first response),
   * `reconnecting`, `closed`.
   */
  onState?: (state: "connecting" | "open" | "reconnecting" | "closed") => void;
  /**
   * Connect again after a drop (the default) and resume. The pause grows with every attempt
   * (100 ms doubling, jittered to half or more of it; capped at 1 s while `urgent()` says so, 5 s
   * otherwise, see `reconnectPauseMs`) and starts again from the first once a welcome or an
   * answer arrives, or at once when the browser fires `online`. An HTTP session the server no longer
   * knows (404) is replaced by a fresh one that attaches after the last event. A refusal that may
   * pass (`speakerPresent`, `overLimit`, `noId`, `journalFailed`, `draining`) is tried again; any
   * other ends the session with `closed` and gives the refusal to `onMessage`. A server that
   * drains before a restart ends the session with `goAway { retryAfterMs }` (and refuses new
   * sessions as `draining { retryAfterMs }`): the client comes back to the same URL after that
   * pause, and neither counts as a failure, so the pause does not grow.
   */
  reconnect?: boolean;
  /**
   * Asked at each drop: true while something waits to go (a capture is speaking, sound is kept),
   * so the pause between attempts stays at 1 s or less.
   */
  urgent?: () => boolean;
}

/**
 * The pause before reconnect attempt `attempt` (0 for the first after a drop), in ms: 100 ·
 * 2^attempt, capped at 1000 when `urgent` and at 5000 otherwise, then a random half to all of it.
 */
export function reconnectPauseMs(attempt: number, urgent?: boolean, random?: () => number): number;

/** A session with a dictation. */
export interface Session {
  /** The dictation's id: keep it like a key. */
  readonly dictationId: string | null;
  /** The last event this client has. */
  readonly lastSeq: number;
  /** The last readiness the hub sent; `null` before the first. */
  readonly readiness: Readiness | null;
  /** The last speakers of each part the hub sent (`speakers` messages), by part. */
  readonly speakers: ReadonlyMap<number, Speakers>;
  /** Failed attempts since the last welcome; a `goAway` or a `draining` refusal is not one. */
  readonly failures: number;
  /**
   * Sends a command and resolves with the core's answer. Rejects when the connection dropped or
   * the HTTP session is gone; a resend is safe, as the hub counts a command once.
   */
  send(command: Command): Promise<Answer>;
  /** Sends sound and resolves with the core's answer. */
  sound(frame: SoundFrame): Promise<Answer>;
  /** Resolves once every message queued before it has arrived. */
  sync(): Promise<void>;
  /** Leaves the dictation. */
  close(): Promise<void>;
}

/** Opens or attaches; rejects with the hub's refusal (`{ kind: "refusal", refusal }`). */
export function connect(options: ConnectOptions): Promise<Session>;

/** Samples as `pcm16le` base64. */
export function pcm16le(samples: Int16Array): string;

/** A binary sound message. */
export function soundMessage(ask: number, frame: SoundFrame): ArrayBuffer;
