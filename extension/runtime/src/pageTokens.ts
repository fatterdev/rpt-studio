// Page-token substitution for Paged.js hosts (docs/FORMAT.md §Page tokens,
// D014 / WP14): `{page}` / `{pages}` in flow body text resolve against the
// chunker's page cursor. Pure DOM, no imports — hosts register the handler
// with Paged.js's `registerHandlers(PageTokensHandler)` before `preview()`;
// `afterRendered(pages)` gives the total: one pass over all pages.
//
// The flow PDF writer resolves the same tokens with a post-pass on the
// laid-out bytes (`rpt-runtime-core::layout`, WP14). Direct browser print
// without Paged.js keeps them literal (documented degradation, §Page tokens).

/** Minimal structural types — the module carries no dependency on Paged.js. */
interface HookLike {
  register(fn: unknown): unknown;
}
interface HooksLike {
  afterRendered?: HookLike;
}
interface CallerLike {
  /** The Previewer's own options: `pageTokens: false` opts a surface out. */
  settings?: { pageTokens?: boolean };
  hooks?: HooksLike;
}

/**
 * Replaces every `{page}`/`{pages}` token in the text nodes under `root`
 * (recursive, text nodes only — attributes and element markup are untouched).
 * `page` is the 1-based page number of `root`, `total` the document's page
 * count. Tokens spanning two text nodes (a chunker break landing inside a
 * token) stay literal — the substitution is per text node, by construction
 * never wider than the token it replaces.
 */
export function substitutePageTokens(root: Node, page: number, total: number): void {
  for (let child = root.firstChild; child; child = child.nextSibling) {
    if (child.nodeType === 3 /* Node.TEXT_NODE */) {
      const data = child.nodeValue ?? "";
      // `{pages}` resolves first (same order as the PDF post-pass); the fast
      // path keeps untouched text nodes unmodified.
      if (data.includes("{")) {
        child.nodeValue = data
          .replace(/\{pages\}/g, String(total))
          .replace(/\{page\}/g, String(page));
      }
    } else {
      substitutePageTokens(child, page, total);
    }
  }
}

/**
 * Stateless Paged.js handler. Mirrors the pagedjs `Handler` base contract
 * without importing it: the constructor binds the hook methods this class
 * implements against the chunker/polisher/caller hooks. The handler is
 * instantiated per render and carries no state between renders. The designer's
 * design view scopes it off per render (`new Previewer({ pageTokens: false })`
 * — the template literal is the WYSIWYG of the intent); every other surface
 * (preview tab, hosts) substitutes by default.
 */
export class PageTokensHandler {
  private enabled: boolean;

  constructor(
    chunker: { hooks?: HooksLike } | undefined,
    polisher: { hooks?: HooksLike } | undefined,
    caller: CallerLike | undefined
  ) {
    this.enabled = caller?.settings?.pageTokens !== false;
    const hooks: HooksLike = {
      ...(chunker?.hooks ?? {}),
      ...(polisher?.hooks ?? {}),
      ...(caller?.hooks ?? {}),
    };
    hooks.afterRendered?.register(this.afterRendered.bind(this));
  }

  afterRendered(pages: Array<{ element?: Node | undefined }>): void {
    if (!this.enabled) {
      return;
    }
    const total = pages.length;
    pages.forEach((page, index) => {
      const element = page.element;
      if (element) {
        substitutePageTokens(element, index + 1, total);
      }
    });
  }
}