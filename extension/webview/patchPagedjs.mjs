// Defensive patches for Paged.js 0.4.3 (applied at bundle time, node_modules stays
// untouched). Found via the browser-level E2E (scripts/test-canvasBrowser.mjs):
//
// 1. createBreakToken: when a break lands on the last child boundary of an
//    element whose subtree has no element children (e.g. a text-only <p>),
//    `walker.lastChild()` is null and `findElement(null, …)` throws
//    "Cannot read properties of null (reading 'getAttribute')" — killing the
//    whole chunk. Both inputs are now guarded; null results fall through to the
//    "pending content" path the surrounding code already handles.
// 2. findEndToken: on detached wrappers (cleared target between re-chunks) the
//    last-child mapping can be null; guard before walking (underflow check).
const PATCHES = [
  {
    from: "const lastChildOfRenderedNodeMatchingFromRendered = findElement(lastChildOfRenderedNodeFromSource, rendered);",
    to: "const lastChildOfRenderedNodeMatchingFromRendered = lastChildOfRenderedNodeFromSource ? findElement(lastChildOfRenderedNodeFromSource, rendered) : null;",
  },
  {
    from: "const walker = document.createTreeWalker(renderedNodeFromSource, NodeFilter.SHOW_ELEMENT);",
    to: "if (!renderedNodeFromSource) { return; }\n\t\t\t\t\t\tconst walker = document.createTreeWalker(renderedNodeFromSource, NodeFilter.SHOW_ELEMENT);",
  },
  {
    from: "\t\tlet original = findElement(lastChild, source);",
    to: "\t\tif (!lastChild) { return; }\n\t\tlet original = findElement(lastChild, source);",
  },
  {
    from: "\t\tlet after = nodeAfter(original);",
    to: "\t\tif (!original) { return; }\n\t\tlet after = nodeAfter(original);",
  },
];

export const pagedjsGuardPatches = {
  name: "pagedjs-guard-patches",
  setup(build) {
    build.onLoad({ filter: /node_modules[\\/]pagedjs[\\/]src[\\/].*layout\.js$/ }, async (args) => {
      const { readFile } = await import("node:fs/promises");
      let contents = await readFile(args.path, "utf8");
      for (const patch of PATCHES) {
        if (!contents.includes(patch.from)) {
          throw new Error(`pagedjs guard patch missing its anchor in ${args.path}: ${patch.from.slice(0, 60)}…`);
        }
        contents = contents.replace(patch.from, patch.to);
      }
      return { contents, loader: "js" };
    });
  },
};