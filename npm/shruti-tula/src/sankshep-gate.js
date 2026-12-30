// The Sankshep quality gate's arithmetic: given each clip's reference and the transcripts heard
// from its PCM and from each Opus bitrate, the per-clip and overall WER, CER and key-term recall,
// their rises against PCM in percentage points, and the verdict. Pure: the bin runs ffmpeg and the
// recogniser and hands the transcripts here.

import { Corpus, cer, keyterms, score, scoreCounts, words, MAX_ALIGN_CELLS } from "./tula.js";

/** The WER may rise by at most this many percentage points (absolute) for the gate to pass. */
export const MAX_WER_RISE_PP = 0.5;

function wordScoreOf(reference, hypothesis, settings) {
  const cells = (words(reference, settings).length + 1) * (words(hypothesis, settings).length + 1);
  return cells > MAX_ALIGN_CELLS ? scoreCounts(reference, hypothesis, settings) : score(reference, hypothesis, settings);
}

/** A ratio in percent (0/0 is 0, n/0 is null), to 0.01. */
function percent(ratio) {
  if (ratio.whole === 0) return ratio.part === 0 ? 0 : null;
  return Math.round((ratio.part * 10_000) / ratio.whole) / 100;
}

function recallOf(expected, found) {
  return expected === 0 ? null : Math.round((found * 10_000) / expected) / 100;
}

function delta(after, before) {
  if (after === null || before === null) return null;
  return Math.round((after - before) * 100) / 100;
}

/** One variant of one clip (or of all of them): WER, CER and recall in percent. */
function measure(corpus) {
  const t = corpus.totals;
  return { wer: percent(corpus.wer()), cer: percent(corpus.cer()), recall: recallOf(t.keytermsExpected, t.keytermsFound), words: t.wordsRef, keyterms: t.keytermsExpected };
}

function add(corpus, id, item, hypothesis, settings) {
  corpus.add(id, wordScoreOf(item.reference, hypothesis, settings));
  corpus.addChars(cer(item.reference, hypothesis, settings));
  corpus.addKeyterms(keyterms(item.reference, hypothesis, item.keyterms ?? [], settings));
}

/**
 * The gate. `clips`: `[{ id, reference, keyterms?, heard: { pcm, "24": text, "32": text } }]`;
 * `bitrates`: the kbps keys of `heard` besides "pcm". Returns `{ clips, overall, pass, reasons }`:
 * per clip and overall, each variant's measures and, for each bitrate, its deltas against PCM.
 */
export function gate(clips, bitrates, { maxWerRisePp = MAX_WER_RISE_PP, settings } = {}) {
  const overall = { pcm: new Corpus(0) };
  for (const rate of bitrates) overall[rate] = new Corpus(0);
  const perClip = [];
  for (const clip of clips) {
    const row = { id: clip.id, variants: {} };
    for (const variant of ["pcm", ...bitrates.map(String)]) {
      const corpus = new Corpus(0);
      add(corpus, clip.id, clip, clip.heard[variant] ?? "", settings);
      add(overall[variant], clip.id, clip, clip.heard[variant] ?? "", settings);
      row.variants[variant] = measure(corpus);
    }
    row.deltas = deltasOf(row.variants, bitrates);
    perClip.push(row);
  }
  const variants = Object.fromEntries(Object.entries(overall).map(([k, c]) => [k, measure(c)]));
  const deltas = deltasOf(variants, bitrates);
  const reasons = [];
  for (const rate of bitrates.map(String)) {
    const d = deltas[rate];
    if (d.wer === null || d.wer > maxWerRisePp) reasons.push(`${rate} kbps: WER rises ${d.wer} pp (at most ${maxWerRisePp})`);
    if (d.recall !== null && d.recall < 0) reasons.push(`${rate} kbps: key-term recall drops ${-d.recall} pp`);
  }
  return { clips: perClip, overall: { variants, deltas }, maxWerRisePp, pass: reasons.length === 0, reasons };
}

function deltasOf(variants, bitrates) {
  const out = {};
  for (const rate of bitrates.map(String)) {
    const [v, p] = [variants[rate], variants.pcm];
    out[rate] = { wer: delta(v.wer, p.wer), cer: delta(v.cer, p.cer), recall: delta(v.recall, p.recall) };
  }
  return out;
}

const fmt = (value) => (value === null ? "-" : value.toFixed(2));
const signed = (value) => (value === null ? "-" : `${value >= 0 ? "+" : ""}${value.toFixed(2)}`);

/** The report as text: a line per clip, the overall line, and the verdict. */
export function report(result, bitrates) {
  const lines = [];
  const head = ["clip", "pcm WER", ...bitrates.map((r) => `${r}k WER (pp)`), "pcm CER", ...bitrates.map((r) => `${r}k CER (pp)`), "pcm recall", ...bitrates.map((r) => `${r}k recall (pp)`)];
  lines.push(head.join("\t"));
  const line = (id, variants, deltas) => [
    id, fmt(variants.pcm.wer), ...bitrates.map((r) => `${fmt(variants[r].wer)} (${signed(deltas[r].wer)})`),
    fmt(variants.pcm.cer), ...bitrates.map((r) => `${fmt(variants[r].cer)} (${signed(deltas[r].cer)})`),
    fmt(variants.pcm.recall), ...bitrates.map((r) => `${fmt(variants[r].recall)} (${signed(deltas[r].recall)})`),
  ].join("\t");
  for (const clip of result.clips) lines.push(line(clip.id, clip.variants, clip.deltas));
  lines.push(line("overall", result.overall.variants, result.overall.deltas));
  lines.push(result.pass ? `PASS: WER rise at most ${result.maxWerRisePp} pp at every bitrate, key-term recall kept` : `FAIL: ${result.reasons.join("; ")}`);
  return lines.join("\n");
}
