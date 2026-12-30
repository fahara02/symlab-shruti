#!/usr/bin/env node
// tula: scores utterances on this machine; nothing is sent anywhere.
//
//   tula <folder | file.jsonl | file.json> [--digits keep|ascii|bengali] [--numbers keep|digits] [--keep-case]
//        [--keep-punctuation] [--worst N] [--json]
//
// Each utterance is { "id", "reference", "hypothesis", "keyterms"?: [..] }. A folder is read
// file by file (*.json, *.jsonl, by name); a .json file holds one utterance or an array of them,
// a .jsonl file one per line. Prints each utterance's WER, CER and key terms found, then the
// corpus (micro-averaged) and the worst utterances.

import { readFileSync, readdirSync, statSync } from "node:fs";
import { basename, extname, join } from "node:path";
import { Corpus, MAX_ALIGN_CELLS, cer, keyterms, permille, score, scoreCounts, words } from "../src/tula.js";

const USAGE =
  "usage: tula <folder | file.jsonl | file.json> [--digits keep|ascii|bengali] [--numbers keep|digits] [--keep-case] " +
  "[--keep-punctuation] [--worst N] [--json]";

function parse(argv) {
  const options = { path: null, settings: {}, worst: 10, json: false };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--digits") options.settings.digits = argv[++i];
    else if (arg === "--numbers") options.settings.numbers = argv[++i];
    else if (arg === "--keep-case") options.settings.lowercase = false;
    else if (arg === "--keep-punctuation") options.settings.stripPunctuation = false;
    else if (arg === "--worst") options.worst = Number.parseInt(argv[++i], 10);
    else if (arg === "--json") options.json = true;
    else if (arg === "--help" || arg === "-h") return null;
    else if (arg.startsWith("--")) throw new Error(`unknown option ${arg}`);
    else options.path = arg;
  }
  if (!options.path || !Number.isSafeInteger(options.worst) || options.worst < 0) return null;
  return options;
}

function fromFile(path) {
  const text = readFileSync(path, "utf8");
  const name = basename(path, extname(path));
  if (extname(path).toLowerCase() === ".jsonl") {
    return text
      .split(/\r?\n/)
      .map((line, index) => [line, index])
      .filter(([line]) => line.trim().length > 0)
      .map(([line, index]) => ({ id: `${name}:${index + 1}`, ...JSON.parse(line) }));
  }
  const value = JSON.parse(text);
  const items = Array.isArray(value) ? value : [value];
  return items.map((item, index) => ({ id: items.length === 1 ? name : `${name}:${index + 1}`, ...item }));
}

function load(path) {
  if (!statSync(path).isDirectory()) return fromFile(path);
  return readdirSync(path)
    .filter((file) => [".json", ".jsonl"].includes(extname(file).toLowerCase()))
    .sort()
    .flatMap((file) => fromFile(join(path, file)));
}

function check(item) {
  if (typeof item.reference !== "string" || typeof item.hypothesis !== "string") {
    throw new Error(`${item.id}: reference and hypothesis must be strings`);
  }
  if (item.keyterms !== undefined && !Array.isArray(item.keyterms)) {
    throw new Error(`${item.id}: keyterms must be an array of strings`);
  }
}

function scoreOne(item, settings) {
  check(item);
  const cells = (words(item.reference, settings).length + 1) * (words(item.hypothesis, settings).length + 1);
  const wordScore = cells > MAX_ALIGN_CELLS
    ? scoreCounts(item.reference, item.hypothesis, settings)
    : score(item.reference, item.hypothesis, settings);
  const charScore = cer(item.reference, item.hypothesis, settings);
  const terms = keyterms(item.reference, item.hypothesis, item.keyterms ?? [], settings);
  return { id: String(item.id), words: wordScore, chars: charScore, keyterms: terms };
}

function percent(ratio) {
  const value = permille(ratio);
  if (value === null) return "n/a";
  return `${Math.floor(value / 10)}.${value % 10}%`;
}

function recall(expected, found) {
  if (expected === 0) return "-";
  return `${found}/${expected} (${percent({ part: found, whole: expected })})`;
}

function printText(results, corpus) {
  for (const r of results) {
    const w = r.words;
    const missed = r.keyterms.missed.length > 0 ? `  missed: ${r.keyterms.missed.join(", ")}` : "";
    console.log(
      `${r.id}\tWER ${percent(w.wer)} (S${w.substitutions} D${w.deletions} I${w.insertions} / ${w.wordsRef})` +
        `\tCER ${percent(r.chars.cer)}\tkey terms ${recall(r.keyterms.expected, r.keyterms.found)}${missed}`,
    );
  }
  const t = corpus.totals;
  const wer = corpus.wer();
  console.log("");
  console.log(`corpus: ${t.utterances} utterances, ${t.wordsRef} reference words`);
  console.log(`  WER ${percent(wer)} (S${t.substitutions} D${t.deletions} I${t.insertions} / ${t.wordsRef})`);
  console.log(`  CER ${percent(corpus.cer())} (${t.charErrors} / ${t.charsRef})`);
  console.log(`  key-term recall ${recall(t.keytermsExpected, t.keytermsFound)}, false alarms ${t.keytermFalseAlarms}`);
  if (corpus.worst.length > 0) {
    console.log(`  worst: ${corpus.worst.map((w) => `${w.id} (${percent(w.wer)})`).join(", ")}`);
  }
}

function main(argv) {
  const options = parse(argv);
  if (options === null) {
    console.error(USAGE);
    return 2;
  }
  const corpus = new Corpus(options.worst);
  const results = load(options.path).map((item) => scoreOne(item, options.settings));
  for (const r of results) {
    corpus.add(r.id, r.words);
    corpus.addChars(r.chars);
    corpus.addKeyterms(r.keyterms);
  }
  if (options.json) {
    const corpusJson = {
      totals: corpus.totals,
      wer: corpus.wer(),
      werPermille: permille(corpus.wer()),
      cer: corpus.cer(),
      cerPermille: permille(corpus.cer()),
      keytermMissRate: corpus.keytermMissRate(),
      worst: corpus.worst,
    };
    console.log(JSON.stringify({ utterances: results, corpus: corpusJson }, null, 2));
  } else {
    printText(results, corpus);
  }
  return 0;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(`tula: ${error.message}`);
  process.exitCode = 1;
}
