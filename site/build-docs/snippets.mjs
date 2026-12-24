// Keeps the code in the documents true. Two marks, each an HTML comment on the line before a
// fenced block:
//
//   <!-- from: crates/.../file.rs -->   the block is copied word for word from that file;
//   <!-- compile: name -->              the block is part of program `name`; every block with the
//                                       same name, in order, makes one program, which is built
//                                       and run against the real crates;
//   <!-- output: name -->               the block is what program `name` prints, exactly.
//
// Every other `rust` block is an error, unless marked <!-- sketch -->: an outline that names what
// does not exist yet, and says so in the text around it.

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const MARK = /^<!--\s*(from|compile|output|sketch)\s*:?\s*([^\s>]*)\s*-->\s*$/;
const FENCE = /^(```+|~~~+)\s*([\w+-]*)\s*$/;

/** True when a program of the documents names the crate. */
function uses(documents, crate) {
  const name = crate.replaceAll("-", "_");
  return [...programs(documents).byName.values()].some((parts) => parts.join("\n").includes(`${name}::`));
}

/** Crates the programs may use, once they exist in the workspace and a program names them. */
const OPTIONAL_CRATES = ["shruti-hear", "shruti-native"];

/** The fenced blocks of a document, each with the mark on the line before it. */
export function codeBlocks(markdown) {
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const found = [];
  for (let at = 0; at < lines.length; at += 1) {
    const fence = FENCE.exec(lines[at].trim());
    if (!fence) continue;
    const body = [];
    let end = at + 1;
    while (end < lines.length && !lines[end].trim().startsWith(fence[1])) {
      body.push(lines[end]);
      end += 1;
    }
    const mark = MARK.exec((lines[at - 1] ?? "").trim());
    found.push({
      line: at + 1,
      language: fence[2],
      code: body.join("\n"),
      mark: mark ? { kind: mark[1], value: mark[2] } : null,
    });
    at = end;
  }
  return found;
}

/** Problems with the code of one document: unmarked Rust, and copies that left their source. */
export function checkBlocks(name, markdown, root) {
  const problems = [];
  for (const block of codeBlocks(markdown)) {
    const where = `${name}:${block.line}`;
    if (block.mark?.kind === "from") {
      const source = readFileSync(join(root, block.mark.value), "utf8").replace(/\r\n?/g, "\n");
      if (!source.includes(block.code)) problems.push(`${where}: not a copy of ${block.mark.value}`);
    } else if (block.language === "rust" && !block.mark) {
      problems.push(`${where}: a rust block needs <!-- from: … -->, <!-- compile: … --> or <!-- sketch -->`);
    }
  }
  return problems;
}

/** Every program the documents compile, by name, in the order its blocks stand, and outputs. */
export function programs(documents) {
  const byName = new Map();
  const outputs = new Map();
  for (const { markdown } of documents) {
    for (const block of codeBlocks(markdown)) {
      if (block.mark?.kind === "output") outputs.set(block.mark.value, `${block.code}\n`);
      if (block.mark?.kind !== "compile") continue;
      const parts = byName.get(block.mark.value) ?? [];
      parts.push(block.code);
      byName.set(block.mark.value, parts);
    }
  }
  return { byName, outputs };
}

/**
 * Writes a crate under target/doc-snippets with one example per program, depending on the
 * workspace's crates by path, and `check.sh`, which builds every program with clippy, runs it,
 * and compares what it prints with the output the documents show.
 */
export function writeSnippetCrate(documents, root) {
  const folder = join(root, "target", "doc-snippets");
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(join(folder, "examples"), { recursive: true });
  mkdirSync(join(folder, "src"), { recursive: true });
  writeFileSync(
    join(folder, "Cargo.toml"),
    [
      "[package]",
      'name = "doc-snippets"',
      'version = "0.0.0"',
      'edition = "2024"',
      "publish = false",
      "",
      "[dependencies]",
      'shruti-core = { path = "../../crates/shruti-core" }',
      'shruti-place = { path = "../../crates/shruti-place" }',
      ...OPTIONAL_CRATES.filter((crate) => uses(documents, crate) && existsSync(join(root, "crates", crate, "Cargo.toml"))).map(
        (crate) => `${crate} = { path = "../../crates/${crate}" }`,
      ),
      "",
      "[workspace]",
      "",
    ].join("\n"),
  );
  writeFileSync(join(folder, "src", "lib.rs"), "//! Code of the documents, built so that it stays true.\n");
  mkdirSync(join(folder, "expected"), { recursive: true });
  const { byName, outputs } = programs(documents);
  const names = [...byName.keys()];
  const script = ['cd "$(dirname "$0")" || exit 1', "cargo clippy --quiet --examples -- -D warnings || exit 1", "failed=0"];
  for (const [name, parts] of byName) {
    writeFileSync(join(folder, "examples", `${name}.rs`), `${parts.join("\n\n")}\n`);
    const run = [`cargo run --quiet --example ${name} > ${name}.out`];
    if (outputs.has(name)) {
      writeFileSync(join(folder, "expected", `${name}.txt`), outputs.get(name));
      run.push(`diff -u expected/${name}.txt ${name}.out`);
    }
    script.push(`${run.join(" && ")} && echo "${name}: ok" || { echo "${name}: FAILED"; failed=1; }`);
  }
  // `crate/example`: an example of a workspace crate, run where it lives.
  for (const [name, output] of outputs) {
    const [crate, example] = name.split("/");
    if (!example) continue;
    writeFileSync(join(folder, "expected", `${example}.txt`), output);
    const run = `(cd ../.. && cargo run --quiet -p ${crate} --example ${example}) > ${example}.out`;
    const compare = `diff -u expected/${example}.txt ${example}.out`;
    script.push(`${run} && ${compare} && echo "${name}: ok" || { echo "${name}: FAILED"; failed=1; }`);
  }
  script.push('exit "$failed"');
  writeFileSync(join(folder, "check.sh"), `${script.join("\n")}\n`);
  return { folder, names };
}
