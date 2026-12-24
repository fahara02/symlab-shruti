// A small Markdown renderer for our own documents: headings, paragraphs, lists (nested by
// indentation), fenced code, tables, block quotes with GitHub alerts, rules, links, images,
// code spans, bold and italic. HTML comments are dropped; other HTML lines pass through, since
// every document is ours. No dependency, so the pages build the same everywhere.

const FENCE = /^(\s*)(```+|~~~+)\s*([\w+-]*)\s*$/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const RULE = /^\s*([-*_])(\s*\1){2,}\s*$/;
const LIST_ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
const TABLE_DIVIDER = /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/;

/** Escapes text for HTML. */
export function escapeHtml(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

/** The id GitHub gives a heading: lower case, punctuation dropped, spaces as dashes. */
export function slug(text) {
  return text
    .toLowerCase()
    .replace(/<[^>]+>/g, "")
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .trim()
    .replace(/\s/g, "-");
}

/** Renders a Markdown document. `options.href(href)` rewrites link targets. */
export function render(markdown, options = {}) {
  const context = {
    href: options.href ?? ((href) => href),
    ids: new Map(),
    headings: [],
  };
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const html = blocks(lines, context);
  return { html, headings: context.headings };
}

/** Renders a run of lines as blocks. */
function blocks(lines, context) {
  const out = [];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (line.trim() === "") {
      index += 1;
      continue;
    }
    const taken = takeBlock(lines, index, context, out);
    index = taken;
  }
  return out.join("\n");
}

/** Renders the block starting at `index`; returns the index after it. */
function takeBlock(lines, index, context, out) {
  const line = lines[index];
  if (line.trimStart().startsWith("<!--")) return skipComment(lines, index);
  if (FENCE.test(line)) return takeFence(lines, index, out);
  const heading = HEADING.exec(line);
  if (heading) {
    out.push(headingHtml(heading[1].length, heading[2], context));
    return index + 1;
  }
  if (RULE.test(line)) {
    out.push("<hr />");
    return index + 1;
  }
  if (line.trimStart().startsWith(">")) return takeQuote(lines, index, context, out);
  if (LIST_ITEM.test(line)) return takeList(lines, index, context, out);
  if (isTableStart(lines, index)) return takeTable(lines, index, context, out);
  if (/^\s*<[a-zA-Z/]/.test(line)) return takeHtml(lines, index, out);
  return takeParagraph(lines, index, context, out);
}

function skipComment(lines, index) {
  let at = index;
  while (at < lines.length && !lines[at].includes("-->")) at += 1;
  return at + 1;
}

function takeFence(lines, index, out) {
  const [, indent, marker, language] = FENCE.exec(lines[index]);
  const body = [];
  let at = index + 1;
  while (at < lines.length && !lines[at].trimStart().startsWith(marker)) {
    body.push(lines[at].startsWith(indent) ? lines[at].slice(indent.length) : lines[at]);
    at += 1;
  }
  const kind = language ? ` class="language-${escapeHtml(language)}"` : "";
  out.push(`<pre><code${kind}>${escapeHtml(body.join("\n"))}</code></pre>`);
  return at + 1;
}

function headingHtml(level, text, context) {
  const base = slug(text.replace(/`/g, "")) || "section";
  const seen = context.ids.get(base) ?? 0;
  context.ids.set(base, seen + 1);
  const id = seen === 0 ? base : `${base}-${seen}`;
  const inner = inline(text, context);
  context.headings.push({ level, id, html: inner });
  return `<h${level} id="${id}"><a class="anchor" href="#${id}">${inner}</a></h${level}>`;
}

function takeQuote(lines, index, context, out) {
  const body = [];
  let at = index;
  while (at < lines.length && lines[at].trimStart().startsWith(">")) {
    body.push(lines[at].trimStart().replace(/^>\s?/, ""));
    at += 1;
  }
  const alert = /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*$/.exec(body[0] ?? "");
  if (alert) {
    const kind = alert[1].toLowerCase();
    const title = `<p class="alert-title">${alert[1][0]}${kind.slice(1)}</p>`;
    out.push(`<div class="alert alert-${kind}">${title}${blocks(body.slice(1), context)}</div>`);
  } else {
    out.push(`<blockquote>${blocks(body, context)}</blockquote>`);
  }
  return at;
}

/** A list and everything indented under its items. */
function takeList(lines, index, context, out) {
  const first = LIST_ITEM.exec(lines[index]);
  const indent = first[1].length;
  const ordered = /\d/.test(first[2]);
  const items = [];
  let at = index;
  let loose = false;
  while (at < lines.length) {
    const match = LIST_ITEM.exec(lines[at]);
    if (!match || match[1].length !== indent || /\d/.test(match[2]) !== ordered) break;
    const contentIndent = match[1].length + match[2].length + 1;
    const body = [match[3]];
    at += 1;
    while (at < lines.length) {
      const next = lines[at];
      if (next.trim() === "") {
        const following = lines[at + 1] ?? "";
        if (leading(following) >= contentIndent && following.trim() !== "") {
          body.push("");
          loose = true;
          at += 1;
          continue;
        }
        break;
      }
      if (leading(next) >= contentIndent) {
        body.push(next.slice(contentIndent));
      } else if (!LIST_ITEM.test(next) && leading(next) > indent) {
        body.push(next.trim());
      } else if (!LIST_ITEM.test(next) && !startsBlock(next)) {
        body.push(next.trim());
      } else {
        break;
      }
      at += 1;
    }
    items.push(body);
    if (lines[at]?.trim() === "" && LIST_ITEM.test(lines[at + 1] ?? "")) {
      const next = LIST_ITEM.exec(lines[at + 1]);
      if (next[1].length === indent) {
        loose = true;
        at += 1;
      }
    }
  }
  const tag = ordered ? "ol" : "ul";
  const start = ordered && Number.parseInt(first[2], 10) !== 1 ? ` start="${Number.parseInt(first[2], 10)}"` : "";
  const html = items.map((body) => `<li>${itemHtml(body, loose, context)}</li>`).join("\n");
  out.push(`<${tag}${start}>\n${html}\n</${tag}>`);
  return at;
}

function itemHtml(body, loose, context) {
  const rendered = blocks(body, context);
  if (loose) return rendered;
  return rendered.replace(/^<p>([\s\S]*?)<\/p>/, "$1");
}

function leading(line) {
  return line.length - line.trimStart().length;
}

function startsBlock(line) {
  return (
    FENCE.test(line) ||
    HEADING.test(line) ||
    RULE.test(line) ||
    line.trimStart().startsWith(">") ||
    line.trimStart().startsWith("<!--")
  );
}

function isTableStart(lines, index) {
  return lines[index].includes("|") && TABLE_DIVIDER.test(lines[index + 1] ?? "");
}

function cells(line) {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  const parts = [];
  let current = "";
  let inCode = false;
  for (let at = 0; at < trimmed.length; at += 1) {
    const letter = trimmed[at];
    if (letter === "\\" && trimmed[at + 1] === "|") {
      current += "|";
      at += 1;
    } else if (letter === "`") {
      inCode = !inCode;
      current += letter;
    } else if (letter === "|" && !inCode) {
      parts.push(current.trim());
      current = "";
    } else {
      current += letter;
    }
  }
  parts.push(current.trim());
  return parts;
}

function takeTable(lines, index, context, out) {
  const head = cells(lines[index]);
  const aligns = cells(lines[index + 1]).map((cell) => {
    if (cell.startsWith(":") && cell.endsWith(":")) return "center";
    if (cell.endsWith(":")) return "right";
    return "";
  });
  const style = (column) => (aligns[column] ? ` style="text-align:${aligns[column]}"` : "");
  const rows = [];
  let at = index + 2;
  while (at < lines.length && lines[at].includes("|") && lines[at].trim() !== "") {
    rows.push(cells(lines[at]));
    at += 1;
  }
  const headHtml = head.map((cell, column) => `<th${style(column)}>${inline(cell, context)}</th>`);
  const bodyHtml = rows.map(
    (row) => `<tr>${head.map((_, column) => `<td${style(column)}>${inline(row[column] ?? "", context)}</td>`).join("")}</tr>`,
  );
  out.push(
    `<div class="table"><table>\n<thead><tr>${headHtml.join("")}</tr></thead>\n<tbody>\n${bodyHtml.join("\n")}\n</tbody>\n</table></div>`,
  );
  return at;
}

function takeHtml(lines, index, out) {
  const body = [];
  let at = index;
  while (at < lines.length && lines[at].trim() !== "") {
    body.push(lines[at]);
    at += 1;
  }
  out.push(body.join("\n"));
  return at;
}

function takeParagraph(lines, index, context, out) {
  const body = [];
  let at = index;
  while (at < lines.length && lines[at].trim() !== "") {
    if (at > index && (startsBlock(lines[at]) || LIST_ITEM.test(lines[at]) || isTableStart(lines, at))) break;
    body.push(lines[at]);
    at += 1;
  }
  const text = body
    .map((line, position) => {
      const last = position === body.length - 1;
      const hard = !last && (/ {2,}$/.test(line) || line.endsWith("\\"));
      const trimmed = line.trim().replace(/\\$/, "");
      return hard ? `${trimmed}<br />` : trimmed;
    })
    .join("\n");
  out.push(`<p>${inline(text, context)}</p>`);
  return at;
}

/** Inline Markdown: code spans, images, links, autolinks, bold and italic. */
export function inline(text, context) {
  const held = [];
  const hold = (html) => {
    held.push(html);
    return `\u0000${held.length - 1}\u0000`;
  };
  let work = text.replace(/(`+)([\s\S]*?[^`])\1(?!`)/g, (_, _ticks, code) =>
    hold(`<code>${escapeHtml(code.trim() === "" ? code : code.replace(/^ (.*) $/, "$1"))}</code>`),
  );
  work = work.replace(/<br\s*\/?>/g, () => hold("<br />"));
  work = work.replace(/!\[([^\]]*)\]\(([^)\s]+)(?:\s+"([^"]*)")?\)/g, (_, alt, src) =>
    hold(`<img src="${escapeHtml(context.href(src))}" alt="${escapeHtml(alt)}" />`),
  );
  work = work.replace(/\[((?:[^\[\]]|\[[^\]]*\])+)\]\(([^)\s]+)(?:\s+"([^"]*)")?\)/g, (_, label, href) =>
    hold(`<a href="${escapeHtml(context.href(href))}">${inline(label, context)}</a>`),
  );
  work = work.replace(/<(https?:\/\/[^>\s]+)>/g, (_, url) => hold(`<a href="${escapeHtml(url)}">${escapeHtml(url)}</a>`));
  work = escapeHtml(work);
  work = work.replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, "<strong>$1</strong>");
  work = work.replace(/(^|[^\p{L}\p{N}_])__(?=\S)([\s\S]*?\S)__(?![\p{L}\p{N}_])/gu, "$1<strong>$2</strong>");
  work = work.replace(/(^|[^*\p{L}\p{N}])\*(?=\S)([^*]*?\S)\*(?![*\p{L}\p{N}])/gu, "$1<em>$2</em>");
  work = work.replace(/(^|[^\p{L}\p{N}_])_(?=\S)([^_]*?\S)_(?![\p{L}\p{N}_])/gu, "$1<em>$2</em>");
  work = work.replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>");
  return work.replace(/\u0000(\d+)\u0000/g, (_, at) => held[Number(at)]);
}
