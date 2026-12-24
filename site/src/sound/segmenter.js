/**
 * Cuts the stream of frames into parts, one per stretch of speech, by loudness alone: a part opens when a frame is
 * clearly louder than the room, and is cut after a pause. A short stretch before the first loud frame is kept, so
 * that a soft first sound is not lost. The engine is told every part's exact samples; the silence between parts is
 * never sent.
 */

const FRAME_MS = 20;

export class Segmenter {
  /**
   * @param {{pauseMs?: number, partMsMax?: number, prerollMs?: number}} options
   * @param {{onOpen(part, partStart), onFrame(part, partStart, offset, pcm), onCut(part, partStart, length),
   *          onLevel?(level: number, speaking: boolean)}} sink
   */
  constructor(options, sink) {
    this.pauseFrames = Math.round((options.pauseMs ?? 700) / FRAME_MS);
    this.maxSamples = Math.round(((options.partMsMax ?? 12_000) * 16_000) / 1000);
    this.prerollFrames = Math.round((options.prerollMs ?? 240) / FRAME_MS);
    this.sink = sink;
    this.floor = 0.004;
    this.preroll = [];
    this.open = undefined;
    this.nextPart = 0;
  }

  /** Root mean square of a frame, from 0 to 1. */
  static level(pcm) {
    let sum = 0;
    for (let index = 0; index < pcm.length; index++) sum += pcm[index] * pcm[index];
    return Math.sqrt(sum / Math.max(1, pcm.length)) / 32768;
  }

  /** One frame of Ison's, starting at `sampleOffset` on the capture's clock. */
  frame(pcm, sampleOffset) {
    const level = Segmenter.level(pcm);
    const loud = level > Math.max(this.floor * 3.2, 0.01);
    if (!loud) this.floor = this.floor * 0.97 + level * 0.03;
    this.sink.onLevel?.(level, this.open !== undefined);
    if (this.open) {
      this.#send(pcm);
      this.open.quiet = loud ? 0 : this.open.quiet + 1;
      if (this.open.quiet >= this.pauseFrames || this.open.length >= this.maxSamples) this.cut();
      return;
    }
    this.preroll.push({ pcm, sampleOffset });
    if (this.preroll.length > this.prerollFrames) this.preroll.shift();
    if (loud) this.#openPart();
  }

  #openPart() {
    const first = this.preroll[0];
    this.open = { part: this.nextPart++, partStart: first.sampleOffset, length: 0, quiet: 0 };
    this.sink.onOpen(this.open.part, this.open.partStart);
    for (const { pcm } of this.preroll) this.#send(pcm);
    this.preroll = [];
  }

  #send(pcm) {
    const { part, partStart, length } = this.open;
    this.sink.onFrame(part, partStart, length, pcm);
    this.open.length += pcm.length;
  }

  /** Cuts the open part now, if one is open. */
  cut() {
    if (!this.open) return;
    const { part, partStart, length } = this.open;
    this.open = undefined;
    this.sink.onCut(part, partStart, length);
  }

  /** The engine cut a part itself (its length limit): the next loud frame opens a new one. */
  cutByEngine(part) {
    if (this.open?.part === part) this.open = undefined;
  }

  get speaking() {
    return this.open !== undefined;
  }
}
