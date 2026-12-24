// The frame of every documentation page: the Symlab header, the navigation, a table of contents
// and the notice every public page carries.

import { posix } from "node:path";

import { escapeHtml } from "./markdown.mjs";

export const REPOSITORY = "https://github.com/fahara02/symlab-shruti";

/** The documents in the navigation, in reading order; the others are listed on the index. */
export const NAVIGATION = [
  { name: "tutorial", label: "Tutorial" },
  { name: "guide", label: "Guide" },
  { name: "javascript", label: "JavaScript" },
  { name: "native", label: "Local models" },
  { name: "faq", label: "FAQ" },
];

const NOTICE =
  "Symlab Shruti is pre-release software under the MIT licence. It is not certified, it is not a medical " +
  "device, and it makes no claim of compliance with any standard.";

/** A link target in docs/NAME.md, as it should stand in site/docs/NAME.html. */
export function pageHref(href, rendered) {
  if (/^([a-z]+:|#)/i.test(href)) return href;
  const [path, fragment] = href.split("#");
  const anchor = fragment === undefined ? "" : `#${fragment}`;
  const resolved = posix.normalize(posix.join("docs", path));
  const doc = /^docs\/([\w-]+)\.md$/.exec(resolved);
  if (doc && rendered.has(doc[1])) return `${doc[1]}.html${anchor}`;
  if (resolved.startsWith("site/docs/")) return `${resolved.slice("site/docs/".length)}${anchor}`;
  return `${REPOSITORY}/blob/main/${resolved}${anchor}`;
}

function navigation(current, rendered) {
  const links = NAVIGATION.filter((entry) => rendered.has(entry.name)).map((entry) => {
    const here = entry.name === current ? ' aria-current="page"' : "";
    return `<a href="${entry.name}.html"${here}>${entry.label}</a>`;
  });
  const all = current === "index" ? ' aria-current="page"' : "";
  links.push(`<a href="index.html"${all}>All documents</a>`);
  links.push(`<a href="${REPOSITORY}">GitHub</a>`);
  return links.join("\n        ");
}

function contents(headings) {
  const second = headings.filter((heading) => heading.level === 2);
  if (second.length < 3) return "";
  const items = second.map((heading) => `<li><a href="#${heading.id}">${heading.html}</a></li>`);
  return `<nav class="contents" aria-label="On this page">
        <p>On this page</p>
        <ol>
          ${items.join("\n          ")}
        </ol>
      </nav>`;
}

/** A whole page. `source` is the document's path in the repository, or null. */
export function page({ name, title, html, headings, source, rendered }) {
  const edit = source
    ? `<p class="source"><a href="${REPOSITORY}/blob/main/${source}">Read ${escapeHtml(source)} on GitHub</a></p>`
    : "";
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>${escapeHtml(title)} · Symlab Shruti</title>
    <meta name="description" content="Symlab Shruti: ${escapeHtml(title)}." />
    <link rel="stylesheet" href="style.css" />
  </head>
  <body>
    <a class="skip" href="#main">Skip to the text</a>
    <header class="top">
      <a class="brand" href="../">Symlab Shruti</a>
      <nav class="pages" aria-label="Documents">
        ${navigation(name, rendered)}
      </nav>
    </header>
    <div class="layout">
      ${contents(headings)}
      <main id="main">
        <article>
${html}
        </article>
        ${edit}
      </main>
    </div>
    <footer>
      <p>${NOTICE}</p>
      <p>Built from the Markdown in <a href="${REPOSITORY}/tree/main/docs">docs/</a> by
        <code>node site/build-docs.mjs</code>.</p>
    </footer>
  </body>
</html>
`;
}
