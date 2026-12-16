import esbuild from "esbuild";
import { copyFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

await esbuild.build({
  entryPoints: ["src/index.ts", "src/pageTokens.ts"],
  bundle: true,
  format: "esm",
  platform: "browser",
  target: "es2020",
  outdir: "dist",
  // The wasm-bindgen glue loads the module via `new URL('…', import.meta.url)`;
  // the file loader copies it next to the output so the relative URL survives.
  loader: { ".wasm": "file" },
  assetNames: "rpt-runtime",
  minify: true,
  sourcemap: false,
  logLevel: "info",
});

// D020 / WP37: the runtime bundle is offline. Paged.js is a dev dependency of
// the extension (the webview already uses it); copy the polyfill next to the
// runtime so `bundleRuntime` ships it and the sample never fetches a CDN.
mkdirSync(fileURLToPath(new URL("./dist", import.meta.url)), { recursive: true });
copyFileSync(
  fileURLToPath(new URL("../node_modules/pagedjs/dist/paged.polyfill.js", import.meta.url)),
  fileURLToPath(new URL("./dist/paged.polyfill.js", import.meta.url))
);
