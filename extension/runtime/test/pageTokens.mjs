// Unit harness for the `pageTokens` module (D014 / WP14): the pure substitution
// over a fragment DOM (happy-dom) and the stateless Paged.js handler. The flow
// PDF golden lives in the Rust runtime (`crates/rpt-runtime-core/tests/pdf.rs`);
// this pins the HTML surface's contract: per-page values, adjacent tokens,
// no growth wider than the token, non-text nodes untouched.
import { existsSync } from "node:fs";
import { Window } from "happy-dom";
import { PageTokensHandler, substitutePageTokens } from "../dist/pageTokens.js";

let failures = 0;
function check(name, cond, detail) {
  if (cond) {
    console.log(`  ok  ${name}`);
  } else {
    failures++;
    console.error(`FAIL  ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

check("dist/pageTokens.js exists", existsSync(new URL("../dist/pageTokens.js", import.meta.url)));

const { document } = new Window();

function fragment(html) {
  const host = document.createElement("div");
  host.innerHTML = html;
  return host;
}

// The §7 golden: per-page values on the fragment DOM.
{
  const root = fragment("<p>Pagina {page} di {pages}</p>");
  substitutePageTokens(root, 3, 7);
  check("pure substitution resolves both tokens",
    root.querySelector("p").textContent === "Pagina 3 di 7",
    root.querySelector("p").textContent);
}

// Repeated tokens and adjacency inside one text node (width invariant: the
// substitution is never wider than the token it replaces).
{
  const root = fragment("<span>P{page}X</span><span>{page}{pages}</span>");
  const before = root.textContent.length;
  substitutePageTokens(root, 2, 10);
  const spans = root.querySelectorAll("span");
  check("adjacent token resolves in place", spans[0].textContent === "P2X", spans[0].textContent);
  check("repeated tokens in one text node", spans[1].textContent === "210", spans[1].textContent);
  check("substitution never grows past the token", root.textContent.length <= before,
    `${root.textContent.length} > ${before}`);
}

// Nested traversal: text inside deep containers resolves; attributes and
// non-text nodes are untouched.
{
  const root = fragment(
    '<section><div><em>{page}</em></div></section><p title="{pages}">ok</p>'
  );
  substitutePageTokens(root, 4, 4);
  check("nested text resolves", root.querySelector("em").textContent === "4");
  check("attributes are not touched", root.querySelector("p").getAttribute("title") === "{pages}");
}

// `{pages}` resolves before `{page}` — a `{page}` prefix is never corrupted by
// the pages pass and vice versa.
{
  const root = fragment("<p>{pages} e {page}</p>");
  substitutePageTokens(root, 3, 9);
  check("token order is preserved", root.querySelector("p").textContent === "9 e 3",
    root.querySelector("p").textContent);
}

// Honest edge: a token split across two text nodes (a chunker break landing
// inside the token) stays literal — substitution is per text node.
{
  const root = fragment("<p>Pa</p><p>ge}</p>");
  const host = document.createElement("div");
  const a = document.createTextNode("{pa");
  const b = document.createTextNode("ge}");
  host.appendChild(a);
  host.appendChild(b);
  root.appendChild(host);
  substitutePageTokens(host, 1, 1);
  check("a token split across text nodes stays literal",
    host.textContent === "{page}" && a.nodeValue === "{pa" && b.nodeValue === "ge}",
    JSON.stringify(host.textContent));
}

// The handler: stateless, one pass over the rendered pages.
{
  const pageA = fragment("<p>Pagina {page} di {pages}</p>");
  const pageB = fragment("<p>Pagina {page} di {pages}</p>");
  new PageTokensHandler().afterRendered([
    { element: pageA },
    { element: pageB },
  ]);
  check("handler substitutes each page against the cursor",
    pageA.querySelector("p").textContent === "Pagina 1 di 2" &&
      pageB.querySelector("p").textContent === "Pagina 2 di 2",
    `${pageA.querySelector("p").textContent} / ${pageB.querySelector("p").textContent}`);
}

// Pages without an element (defensive) and empty pages are tolerated.
{
  new PageTokensHandler().afterRendered([{ element: undefined }, {}]);
  check("handler tolerates page-less entries", true);
}

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll pageTokens checks passed.");