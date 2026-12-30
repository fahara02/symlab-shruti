#!/usr/bin/env node
// sankshep-gate: the quality gate Sankshep (the Opus codec on the speech path) must pass before it
// is switched on. For every WAV clip: encode it with ffmpeg (libopus) at each bitrate, decode it
// back with libopus, have the recogniser hear the original and each decoded copy, and score all
// of them with Tula against the clip's reference. Nothing is sent anywhere by this tool itself;
// the recogniser command decides what it calls.
//
//   sankshep-gate --clips <folder of .wav> --references <file.jsonl | folder> --recogniser "<command>"
//                 [--ffmpeg <command>] [--bitrates 24,32] [--max-wer-rise 0.5] [--work <dir>] [--json]
//
// References: { "id", "reference", "keyterms"?: [..] } per clip, id = the WAV's name without
// ".wav" (a .jsonl file, a .json array, or a folder of them). The recogniser command is run once
// per WAV with its path appended (or put where `{wav}` stands) and prints the transcript.
// Exit code 0: pass; 1: fail; 2: a usage or tool error.

import { execSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, extname, join, resolve } from "node:path";
import { MAX_WER_RISE_PP, gate, report } from "../src/sankshep-gate.js";

const USAGE =
  "usage: sankshep-gate --clips <folder> --references <file.jsonl|folder> --recogniser \"<command>\" " +
  "[--ffmpeg <command>] [--bitrates 24,32] [--max-wer-rise 0.5] [--work <dir>] [--json]";

function parse(argv) {
  const o = { ffmpeg: "ffmpeg", bitrates: [24, 32], maxWerRise: MAX_WER_RISE_PP, json: false };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const value = () => {
      if (i + 1 >= argv.length) throw new Error(`${arg} needs a value`);
      return argv[++i];
    };
    if (arg === "--clips") o.clips = value();
    else if (arg === "--references") o.references = value();
    else if (arg === "--recogniser") o.recogniser = value();
    else if (arg === "--ffmpeg") o.ffmpeg = value();
    else if (arg === "--bitrates") o.bitrates = value().split(",").map((s) => Number(s.trim()));
    else if (arg === "--max-wer-rise") o.maxWerRise = Number(value());
    else if (arg === "--work") o.work = value();
    else if (arg === "--json") o.json = true;
    else if (arg === "--help" || arg === "-h") return null;
    else throw new Error(`unknown argument ${arg}`);
  }
  if (!o.clips || !o.references || !o.recogniser) return null;
  if (o.bitrates.length === 0 || !o.bitrates.every((b) => Number.isSafeInteger(b) && b >= 6 && b <= 510)) throw new Error("--bitrates: kbps from 6 to 510");
  if (!(Number.isFinite(o.maxWerRise) && o.maxWerRise >= 0)) throw new Error("--max-wer-rise: percentage points, 0 or more");
  return o;
}

function readReferences(path) {
  const files = statSync(path).isDirectory()
    ? readdirSync(path).filter((f) => [".json", ".jsonl"].includes(extname(f).toLowerCase())).sort().map((f) => join(path, f))
    : [path];
  const items = [];
  for (const file of files) {
    const text = readFileSync(file, "utf8");
    if (extname(file).toLowerCase() === ".jsonl") items.push(...text.split(/\r?\n/).filter((l) => l.trim()).map((l) => JSON.parse(l)));
    else items.push(...[JSON.parse(text)].flat());
  }
  const byId = new Map();
  for (const item of items) {
    if (typeof item.id !== "string" || typeof item.reference !== "string") throw new Error("each reference needs an id and a reference");
    if (item.keyterms !== undefined && !Array.isArray(item.keyterms)) throw new Error(`${item.id}: keyterms must be an array`);
    byId.set(item.id, item);
  }
  return byId;
}

const quote = (text) => JSON.stringify(String(text));

function run(command) {
  return execSync(command, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 16 << 20 });
}

function hear(recogniser, wav) {
  const command = recogniser.includes("{wav}") ? recogniser.replaceAll("{wav}", quote(wav)) : `${recogniser} ${quote(wav)}`;
  return run(command).trim();
}

/** Encodes a WAV at `kbps` with libopus (20 ms frames, mono, 16 kHz) and decodes it back. */
function roundTrip(ffmpeg, wav, kbps, work) {
  const name = basename(wav, extname(wav));
  const ogg = join(work, `${name}.${kbps}k.ogg`);
  const back = join(work, `${name}.${kbps}k.wav`);
  run([ffmpeg, "-y", "-loglevel", "error", "-i", quote(wav), "-ac", "1", "-ar", "16000", "-c:a", "libopus", "-b:a", `${kbps}k`, "-frame_duration", "20", "-application", "voip", quote(ogg)].join(" "));
  run([ffmpeg, "-y", "-loglevel", "error", "-c:a", "libopus", "-i", quote(ogg), "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", quote(back)].join(" "));
  return back;
}

function main() {
  let o;
  try {
    o = parse(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    return 2;
  }
  if (!o) {
    console.error(USAGE);
    return 2;
  }
  try {
    const references = readReferences(o.references);
    const wavs = readdirSync(o.clips).filter((f) => extname(f).toLowerCase() === ".wav").sort().map((f) => resolve(o.clips, f));
    if (wavs.length === 0) throw new Error(`no .wav clip in ${o.clips}`);
    const work = o.work ? resolve(o.work) : mkdtempSync(join(tmpdir(), "sankshep-gate-"));
    mkdirSync(work, { recursive: true });
    const clips = [];
    for (const wav of wavs) {
      const id = basename(wav, extname(wav));
      const ref = references.get(id);
      if (!ref) throw new Error(`no reference for clip ${id}`);
      const heard = { pcm: hear(o.recogniser, wav) };
      for (const kbps of o.bitrates) heard[String(kbps)] = hear(o.recogniser, roundTrip(o.ffmpeg, wav, kbps, work));
      clips.push({ ...ref, heard });
    }
    const result = gate(clips, o.bitrates, { maxWerRisePp: o.maxWerRise });
    console.log(o.json ? JSON.stringify({ ...result, bitrates: o.bitrates }, null, 2) : report(result, o.bitrates.map(String)));
    return result.pass ? 0 : 1;
  } catch (error) {
    console.error(`sankshep-gate: ${String(error?.stderr || error?.message || error).trim()}`);
    return 2;
  }
}

process.exitCode = main();
