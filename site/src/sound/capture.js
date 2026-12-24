/**
 * Sound in: a microphone, or a prepared clip played into a live track, captured by Symlab Ison as 16 kHz frames of
 * 16-bit samples. A clip takes exactly the path a microphone takes, so the lab without a microphone tests the same
 * code. Nothing here sends sound anywhere: frames go to the segmenter, and from there to the engine on this page.
 */
import { isIsonError, prepareCapture } from "@fhr-den/symlab-ison";
import { fetchPinned } from "../hearing/fetch-pinned.js";

let prepared;

/** Ison's worklet and worker load before anyone presses a button. */
export function prepare() {
  prepared ??= prepareCapture({
    workletUrl: new URL("./ison/worklet.js", import.meta.url),
    workerUrl: new URL("./ison/worker.js", import.meta.url),
  });
  prepared.ready.catch(() => undefined);
  return prepared;
}

/** The microphone as a track. */
async function microphone() {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  const [track] = stream.getAudioTracks();
  return { track, dispose: () => track.stop(), ended: new Promise(() => undefined) };
}

/** A prepared clip played into a track, with a second of quiet after it so that its last part is cut. */
async function clipTrack(clip, audible) {
  const bytes = await fetchPinned(clip);
  const context = new AudioContext();
  const audio = await context.decodeAudioData(bytes);
  const destination = context.createMediaStreamDestination();
  const player = context.createBufferSource();
  player.buffer = audio;
  player.connect(destination);
  if (audible) player.connect(context.destination);
  const tail = Math.round((audio.duration + 1.2) * 1000);
  player.start(context.currentTime + 0.3);
  const [track] = destination.stream.getAudioTracks();
  const ended = new Promise((resolve) => setTimeout(resolve, tail + 300));
  return {
    track,
    ended,
    dispose: () => {
      track.stop();
      void context.close();
    },
  };
}

export function explain(error) {
  if (error?.name === "NotAllowedError") return "The microphone was not allowed. Prepared clips need no permission.";
  if (error?.name === "NotFoundError") return "No microphone was found. Try the prepared clips.";
  return isIsonError(error) ? `${error.code}: ${error.message}` : String(error?.message ?? error);
}

/**
 * Starts capturing. `onFrame(pcm, sampleOffset)` gets a copy of every frame; `sampleOffset` counts from the start of
 * this capture. Resolves to a session with `stop()`, `done` (the capture ended) and `ended` (a clip finished).
 */
export async function startCapture({ source, clip, audible }, onFrame, onTrouble) {
  const input = source === "microphone" ? await microphone() : await clipTrack(clip, audible);
  const capture = prepare();
  prepared = undefined; // One capture per preparation; the next one is prepared when this one ends.
  let session;
  try {
    session = await capture.start(input.track, {
      bufferMs: 600,
      onEvent(event) {
        if (event.type === "frame") onFrame(new Int16Array(event.pcm.slice(0, event.samples * 2)), event.sampleOffset);
        else if (event.type === "error") onTrouble(`${event.code} at sample ${event.sampleOffset}`);
      },
    });
  } catch (error) {
    input.dispose();
    capture.dispose();
    prepare();
    throw error;
  }
  const release = () => {
    input.dispose();
    capture.dispose();
    prepare();
  };
  session.done.then(release, release);
  return {
    ended: input.ended,
    done: session.done,
    async stop() {
      await session.stop().catch(() => undefined);
    },
  };
}
