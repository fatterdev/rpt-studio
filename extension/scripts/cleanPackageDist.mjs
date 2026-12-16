// Clears the host and webview output folders before a release build so stale
// development artifacts (source maps, an old wasm copy, removed bundles) can
// never leak into the VSIX. `runtime/dist` is intentionally kept: it is built
// by `build:wasm:web` and is the single shipped web runtime.
import { rmSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const extensionRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  ".."
);

for (const relative of ["dist", "webview/dist"]) {
  rmSync(path.join(extensionRoot, relative), { recursive: true, force: true });
  console.log(`cleaned ${relative}`);
}
