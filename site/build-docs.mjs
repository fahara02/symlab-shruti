// Builds the documentation pages of the site from docs/*.md, with no dependency but Node.
//
//   node site/build-docs.mjs            refresh the settings table in docs/guide.md, check the
//                                       code in the documents, write site/docs/*.html
//   node site/build-docs.mjs --check    change nothing; fail when anything above is out of date
//   node site/build-docs.mjs --snippets write target/doc-snippets, a crate holding every program
//                                       of the documents (then: cargo run --example <name> there)
//
// Node 18 or newer.

import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { render } from "./build-docs/markdown.mjs";
import { NAVIGATION, page, pageHref } from "./build-docs/page.mjs";
import { withSettings } from "./build-docs/settings.mjs";
import { checkBlocks, writeSnippetCrate } from "./build-docs/snippets.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const docsFolder = join(root, "docs");
const outFolder = join(root, "site", "docs");
const mode = process.argv[2] ?? "--write";

function main() {
  if (!["--write", "--check", "--snippets"].includes(mode)) {
    console.error(`unknown option ${mode}; use --check or --snippets, or nothing`);
    return 2;
  }
  const problems = [];
  const documents = readDocuments(problems);
  for (const document of documents) {
    problems.push(...checkBlocks(`docs/${document.name}.md`, document.markdown, root));
  }
  if (mode === "--snippets") {
    const { folder, names } = writeSnippetCrate(documents, root);
    console.log(`${folder}: ${names.join(", ")}`);
  } else {
    writePages(documents, problems);
  }
  for (const problem of problems) console.error(problem);
  return problems.length === 0 ? 0 : 1;
}

/** Every docs/*.md, with the guide's settings table refreshed. */
function readDocuments(problems) {
  const names = readdirSync(docsFolder)
    .filter((file) => file.endsWith(".md"))
    .map((file) => file.slice(0, -3))
    .sort();
  return names.map((name) => {
    const path = join(docsFolder, `${name}.md`);
    const markdown = readFileSync(path, "utf8").replace(/\r\n?/g, "\n");
    if (name !== "guide") return { name, markdown };
    const fresh = withSettings(markdown, root);
    if (fresh !== markdown) {
      if (mode === "--write") writeFileSync(path, fresh);
      else if (mode === "--check") problems.push("docs/guide.md: settings table out of date; run node site/build-docs.mjs");
    }
    return { name, markdown: fresh };
  });
}

/** Writes, or in check mode compares, every page and the index. */
function writePages(documents, problems) {
  const rendered = new Set(documents.map((document) => document.name));
  const pages = new Map();
  const summaries = [];
  for (const document of documents) {
    const href = (target) => pageHref(target, rendered);
    const { html, headings } = render(document.markdown, { href });
    const title = titleOf(document);
    summaries.push({ name: document.name, title, summary: summaryOf(document.markdown) });
    const source = `docs/${document.name}.md`;
    pages.set(`${document.name}.html`, page({ name: document.name, title, html, headings, source, rendered }));
  }
  pages.set("index.html", indexPage(summaries, rendered));
  for (const [file, html] of pages) {
    const path = join(outFolder, file);
    const old = existsSync(path) ? readFileSync(path, "utf8") : null;
    if (old === html) continue;
    if (mode === "--check") problems.push(`site/docs/${file}: out of date; run node site/build-docs.mjs`);
    else writeFileSync(path, html);
  }
  for (const file of readdirSync(outFolder).filter((file) => file.endsWith(".html"))) {
    if (pages.has(file)) continue;
    if (mode === "--check") problems.push(`site/docs/${file}: no document makes it`);
    else rmSync(join(outFolder, file));
  }
}

function titleOf(document) {
  const heading = /^#\s+(.+)$/m.exec(document.markdown);
  return heading ? heading[1].replace(/[`*]/g, "").trim() : document.name;
}

/** The first sentence of the first paragraph, as plain text. */
function summaryOf(markdown) {
  const paragraph = markdown
    .split("\n")
    .map((line) => line.trim())
    .find((line) => line !== "" && !/^(#|<|\||`|-|>|\*|\d+\.|\[!)/.test(line));
  if (!paragraph) return "";
  const plain = paragraph.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[`*_]/g, "");
  const end = plain.search(/[.:](\s|$)/);
  return end < 0 ? plain : plain.slice(0, end + 1);
}

function indexPage(summaries, rendered) {
  const order = NAVIGATION.map((entry) => entry.name);
  const first = summaries
    .filter((entry) => order.includes(entry.name))
    .sort((one, other) => order.indexOf(one.name) - order.indexOf(other.name));
  const rest = summaries.filter((entry) => !order.includes(entry.name));
  const list = (entries) =>
    entries
      .map((entry) => `<li><a href="${entry.name}.html">${entry.title}</a> ${entry.summary}</li>`)
      .join("\n");
  const html = `<h1 id="documents">Documents</h1>
<p>Start with the tutorial: a dictation in Rust, placing with rules, the browser, and local models. The guide explains
every idea and every setting. The FAQ answers the rest, and says where to ask.</p>
<h2 id="start-here">Start here</h2>
<ul class="documents">
${list(first)}
</ul>
<h2 id="records">Records of the project</h2>
<ul class="documents">
${list(rest)}
</ul>`;
  const headings = [];
  return page({ name: "index", title: "Documents", html, headings, source: null, rendered });
}

process.exitCode = main();
