import esbuild from "esbuild";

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