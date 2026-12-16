import esbuild from "esbuild";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { pagedjsGuardPatches } from "./patchPagedjs.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const production = process.argv.includes("--production");

// The runtime client imports the web wasm through esbuild's `?url` file loader
// so the standalone `@rpt-studio/runtime` package can resolve a sibling asset.
// In a webview the host always posts the wasm resource URI and the client calls
// `createRuntime({ wasm: bytes })`, so that default URL is never fetched — and
// emitting a second ~2.2 MB copy into webview/dist would duplicate
// `runtime/dist/rpt-runtime.wasm`. Stub the URL instead of copying the bytes.
const runtimeWasmUrlStub = {
  name: "runtime-wasm-url-stub",
  setup(build) {
    build.onResolve({ filter: /\.wasm\?url$/ }, (args) => ({
      path: args.path,
      namespace: "runtime-wasm-url",
    }));
    build.onLoad({ filter: /.*/, namespace: "runtime-wasm-url" }, () => ({
      contents: 'export default "rpt-runtime.wasm";',
      loader: "js",
    }));
  },
};

const common = {
  bundle: true,
  format: "iife",
  jsx: "automatic",
  target: ["es2022"],
  sourcemap: !production,
  minify: production,
  // Keep the bundled dependency license headers (the vsix ships LICENSE and
  // NOTICE; `eof` preserves the per-file legal comments at the end).
  legalComments: "eof",
  // UTF-8 source text (Italian copy) is smaller than ASCII escapes; webview
  // documents declare <meta charset="utf-8">.
  charset: "utf8",
  logLevel: "info",
  absWorkingDir: here,
  plugins: [pagedjsGuardPatches, runtimeWasmUrlStub],
};

await esbuild.build({
  ...common,
  entryPoints: ["src/designer/canvas.tsx"],
  outfile: "dist/designer.js",
});

await esbuild.build({
  ...common,
  entryPoints: ["src/preview/main.ts"],
  outfile: "dist/preview.js",
});

await esbuild.build({
  ...common,
  entryPoints: ["src/props/main.tsx"],
  outfile: "dist/props.js",
});

await esbuild.build({
  ...common,
  entryPoints: ["src/losses/main.tsx"],
  outfile: "dist/losses.js",
});
