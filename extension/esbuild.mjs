import esbuild from "esbuild";
import { copyFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const extensionRoot = path.dirname(fileURLToPath(import.meta.url));
const production = process.argv.includes("--production");
const watch = process.argv.includes("--watch");

const extensionCtx = await esbuild.context({
  entryPoints: ["src/extension.ts"],
  bundle: true,
  format: "cjs",
  platform: "node",
  target: "node18",
  outfile: "dist/extension.js",
  external: ["vscode"],
  sourcemap: !production,
  minify: production,
  // UTF-8 source text (Italian copy) is smaller than ASCII escapes.
  charset: "utf8",
  logLevel: "info",
});

// The MCP stdio server (WP22): plain Node, no `vscode` import. Leaving the
// module unresolved (no `external`) turns a stray vscode import into a build
// error instead of a runtime crash.
const mcpCtx = await esbuild.context({
  entryPoints: ["src/mcp/server.ts"],
  bundle: true,
  format: "cjs",
  platform: "node",
  target: "node18",
  outfile: "dist/mcp-server.cjs",
  sourcemap: !production,
  minify: production,
  charset: "utf8",
  logLevel: "info",
});

// The AI-assisted import CLI: plain Node, same wasm facades, no `vscode`.
const aiImportCtx = await esbuild.context({
  entryPoints: ["src/aiImportCli.ts"],
  bundle: true,
  format: "cjs",
  platform: "node",
  target: "node18",
  outfile: "dist/ai-import.cjs",
  sourcemap: !production,
  minify: production,
  charset: "utf8",
  logLevel: "info",
});

// `reports://schema/v2` serves the canonical schema from the bundle folder.
mkdirSync(path.join(extensionRoot, "dist"), { recursive: true });
copyFileSync(
  path.resolve(extensionRoot, "..", "docs", "formats", "ir-schema-v2.json"),
  path.join(extensionRoot, "dist", "ir-schema-v2.json")
);

if (watch) {
  await Promise.all([extensionCtx.watch(), mcpCtx.watch(), aiImportCtx.watch()]);
} else {
  await Promise.all([extensionCtx.rebuild(), mcpCtx.rebuild(), aiImportCtx.rebuild()]);
  await Promise.all([extensionCtx.dispose(), mcpCtx.dispose(), aiImportCtx.dispose()]);
}
