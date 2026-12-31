/**
 * Sound in: the microphone, or a synthesized sample played into a live track, captured by Symlab Ison as 16 kHz
 * frames of 16-bit samples. A sample takes exactly the path a microphone takes, so the page without a microphone
 * tests the same code. Nothing here sends sound anywhere: frames go to the segmenter, and from there to the engine.
 *
 * Browsers start audio only in answer to a person's press. Ison's audio context is therefore made inside the press,
 * never at page load: one made earlier is born suspended, and Firefox and Safari refuse to resume it once the press
 * is over (a model download later), so the capture would never start.
 */
import { isIsonError, prepareCapture } from "@fhr-den/symlab-ison";

/**
 * Ison's files, and its audio context at the device's own rate: Ison's worklet converts to 16 kHz itself, and the
 * browser converts nothing. A browser may refuse to connect a 48 kHz microphone to a 16 kHz context (Ison 1.3's
 * default); Ison 1.4 makes the device's rate its default for that reason.
 */
const isonFiles = () => ({
  contextRate: "device",
  workletUrl: new URL("./ison/worklet.js", import.meta.url),
  workerUrl: new URL("./ison/worker.js", import.meta.url),
});

/** Ison's worklet and worker, loaded into an audio context made now. Call it inside the person's press. */
export function prepare() {
  const prepared = prepareCapture(isonFiles());
  prepared.ready.catch(() => undefined);
  return prepared;
}

/** Can this page ask for a microphone at all? */
export function microphoneReachable() {
  return Boolean(globalThis.isSecureContext && navigator.mediaDevices?.getUserMedia);
}

/** The microphone's permission as the browser says it now: "granted", "denied", "prompt", or "unknown". */
export async function microphonePermission() {
  try {
    const status = await navigator.permissions.query({ name: "microphone" });
    return status.state;
  } catch {
    return "unknown";
  }
}

/** Asks for the microphone. Call it inside the person's press. */
export async function openMicrophone() {
  if (!microphoneReachable()) throw Object.assign(new Error("no mediaDevices"), { name: "Unreachable" });
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  const [track] = stream.getAudioTracks();
  if (!track) throw Object.assign(new Error("no audio track"), { name: "NotFoundError" });
  return { track, dispose: () => track.stop(), ended: new Promise(() => undefined) };
}

/**
 * A sample as a track: quiet until `play()`, then the sample, then a moment of quiet so that its last part is cut.
 * The context is made here, inside the press, for the same reason as Ison's; the sample plays once the model is ready.
 */
export function sampleTrack(sample, audible) {
  const context = new AudioContext();
  const destination = context.createMediaStreamDestination();
  const [track] = destination.stream.getAudioTracks();
  const decoded = fetch(sample.url).then(async (response) => {
    if (!response.ok) throw new Error(`The sample could not be fetched: its server answered ${response.status}.`);
    return context.decodeAudioData(await response.arrayBuffer());
  });
  decoded.catch(() => undefined);
  let finished;
  const ended = new Promise((resolve) => (finished = resolve));
  return {
    track,
    /** Resolves when the sample and its quiet tail are over. */
    ended,
    async play() {
      const audio = await decoded;
      if (context.state === "suspended") await context.resume();
      const player = context.createBufferSource();
      player.buffer = audio;
      player.connect(destination);
      if (audible) player.connect(context.destination);
      // Over when the sound itself has played, however late it started, and a quiet tail has let its last part cut.
      player.addEventListener("ended", () => setTimeout(finished, 2_400), { once: true });
      player.start(context.currentTime + 0.4);
    },
    dispose: () => {
      track.stop();
      void context.close().catch(() => undefined);
    },
  };
}

/**
 * What went wrong, in plain words, and what to do. `fallback` says whether to offer typing and the samples.
 * @returns {{title: string, text: string, fallback: boolean}}
 */
export function explain(error, permission = "unknown") {
  const name = error?.name;
  const code = isIsonError(error) ? error.code : undefined;
  if (name === "Unreachable") {
    return {
      title: "This page cannot reach a microphone here.",
      text: "Browsers give microphones only to secure (https) pages with a recent browser. Type your card instead, or play a sample.",
      fallback: true,
    };
  }
  if (name === "NotAllowedError" || name === "PermissionDeniedError" || name === "SecurityError") {
    if (permission === "denied") {
      return {
        title: "The microphone is blocked for this page.",
        text: "To use it, open the site settings by the address bar (the lock or sliders icon), allow the microphone, and press Start again. Or type your card, or play a sample.",
        fallback: true,
      };
    }
    return {
      title: "The microphone was not allowed.",
      text: "Press Start and choose Allow when the browser asks. Or type your card, or play a sample.",
      fallback: true,
    };
  }
  if (name === "NotFoundError" || name === "OverconstrainedError" || name === "DevicesNotFoundError") {
    return {
      title: "No microphone was found.",
      text: "Plug one in and press Start again, or type your card, or play a sample.",
      fallback: true,
    };
  }
  if (name === "NotReadableError" || name === "TrackStartError" || name === "AbortError") {
    return {
      title: "The microphone is busy or switched off.",
      text: "Another app may be using it, or it is muted by a switch or the system settings. Free it and press Start again, or type your card.",
      fallback: true,
    };
  }
  if (name === "NotSupportedError") {
    return {
      title: "This browser would not open the microphone here.",
      text: "Try a recent Chrome, Edge, Firefox or Safari, or type your card, or play a sample.",
      fallback: true,
    };
  }
  if (code === "WORKLET_UNAVAILABLE" || code === "WORKLET_LOAD_FAILED" || code === "WORKER_LOAD_FAILED") {
    return {
      title: "This browser could not start the sound recorder of the page.",
      text: "It needs AudioWorklet and module workers: a recent Chrome, Edge, Firefox or Safari has them. You can still type your card.",
      fallback: true,
    };
  }
  if (code === "START_TIMEOUT" || code === "CONTEXT_SUSPENDED") {
    return {
      title: "The browser did not start the sound.",
      text: `Press Start again. If it keeps happening, reload the page, or type your card. (Ison said ${code}.)`,
      fallback: true,
    };
  }
  if (code) {
    return { title: "The sound stopped.", text: `Press Start again. (Ison said ${code}: ${error.message})`, fallback: true };
  }
  if (error?.stage === "model") {
    return {
      title: "The speech model could not be loaded.",
      text: `${error.message} Check the connection and press Start again; nothing was used that did not match its checksum.`,
      fallback: true,
    };
  }
  return { title: "Something went wrong.", text: `${String(error?.message ?? error)} Press Start again, or type your card.`, fallback: true };
}

/**
 * Starts capturing a track with a capture prepared in the same press. `onFrame(pcm, sampleOffset)` gets a copy of
 * every frame; `sampleOffset` counts from the start of this capture. Resolves to a session with `stop()` and `done`.
 */
export async function startCapture(prepared, input, onFrame, onTrouble) {
  let session;
  try {
    session = await prepared.start(input.track, {
      bufferMs: 600,
      onEvent(event) {
        if (event.type === "frame") onFrame(new Int16Array(event.pcm.slice(0, event.samples * 2)), event.sampleOffset);
        else if (event.type === "error") onTrouble(`${event.code} at sample ${event.sampleOffset}`);
      },
    });
  } catch (error) {
    input.dispose();
    prepared.dispose();
    throw error;
  }
  const release = () => {
    input.dispose();
    prepared.dispose();
  };
  session.done.then(release, release);
  return {
    done: session.done,
    async stop() {
      await session.stop().catch(() => undefined);
    },
  };
}
