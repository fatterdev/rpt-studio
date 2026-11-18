import esbuild from "esbuild";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { pagedjsGuardPatches } from "./patchPagedjs.mjs";

const here = dirname(fileURLToPath(import.meta.url));

const common = {
  bundle: true,
  format: "iife",
  jsx: "automatic",
  target: ["es2022"],
  sourcemap: true,
  logLevel: "info",
  absWorkingDir: here,
  plugins: [pagedjsGuardPatches],
  // The expression engine's wasm (D014 / WP5) is emitted as a sibling asset;
  // the panels post its webview URI and the runtime client fetches it.
  loader: { ".wasm": "file" },
  assetNames: "runtime-wasm",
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
