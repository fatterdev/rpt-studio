# crates/ — Rust workspace (D009)

The project's core logic is Rust, compiled to WASM and consumed by the VS Code extension; TypeScript is a thin shell.

| Crate | Role |
|-------|------|
| `rpt-core` | Project IR types (v0/v1, serde), mirroring `docs/ir-schema.json` 1:1 |
| `rpt-import-core` | Source models → Project IR (Crystal: `rpt-reader`/`rpt-model`), with the loss ledger ([docs/LOSS-MAP.md](../docs/LOSS-MAP.md)) |
| `rpt-model-core` | Neutral data-model parsers (JSON Schema, JSON/XML samples, XSD, CSV/TSV, dataset descriptor) and deterministic sample generation ([docs/formats/data-model.md](../docs/formats/data-model.md)) |
| `rpt-import-wasm` | wasm-bindgen facade: `probe(bytes)` / `import_report(bytes, sourceName)` + `import_data_model(format, bytes)` / `model_sample_data(irJson)` |
| `rpt-export-core` | Project IR → template files (Handlebars, Liquid, Razor, Vue) |
| `rpt-export-wasm` | wasm-bindgen facade: `exporters()` / `export_report(irJson, exporterId, optionsJson)` |
| `rpt-runtime-core` | Client runtime: `.rpts` + data → rendered HTML (v1) / PDF bytes (v2 writer: base-14 fonts, flow layout in `layout.rs`, serializer in `pdf.rs`; shared `@page`/style conventions with `rpt-export-core::css`) |
| `rpt-runtime-wasm` | wasm-bindgen facade: `render_to_html(irJson, dataJson, optionsJson)` / `render_to_pdf(...)` → `{ bytes, warnings }` / `supported_format_versions()` / `sample_data(irJson)` |

The neutral data model (D019) is parsed by `rpt-model-core` and exposed through
the import facade:

- `import_data_model(format, bytes)` — `format` is
  `json-schema|json-sample|xsd|xml|csv|tsv|dataset`; returns the `DataModel`
  JSON (`docs/formats/rpts-v2.md` §9.1) or a `code at path: message` error.
- `model_sample_data(irJson)` — reads every `dataSources[].model` and returns
  the deterministic `sample-data.json` object (two rows per array).

The supported subsets and the error codes are normative in
[docs/formats/data-model.md](../docs/formats/data-model.md).

Non-Rust delivery shells: `extension/runtime/` is the `@rpt-studio/runtime` npm
package (web-target wasm build + esbuild bundle, consumed by web clients —
[docs/RUNTIME.md](../docs/RUNTIME.md)); `extension/vendor/` holds the generated
nodejs wasm builds the extension host requires.

Dependencies on [MrSrsen/rpt-rs](https://github.com/MrSrsen/rpt-rs) (MPL-2.0) are git-pinned to a commit in the root
`Cargo.toml` — upstream is not on crates.io and its API is unstable; upgrade consciously.

Toolchain: see `rust-toolchain.toml`; MSRV is declared in the root `Cargo.toml` (`rust-version`, currently 1.92 to
match rpt-rs).

Build & test:

```sh
cargo build
cargo test
```

The extension loads compiled wasm, but **the wasm packages are generated
artifacts, not tracked in git**: `extension/vendor/`,
`extension/runtime/wasm/`, `extension/runtime/dist/`, `extension/webview/dist/`
and `extension/dist/` are gitignored (`docs/TODO.md` §0). A
fresh clone builds them before the extension:

```sh
cd extension
npm install
npm run build:wasm
npm run build:wasm:web
npm run compile
```

- `npm run build:wasm` — node-target facades (`rpt-import`, `rpt-export`,
  `rpt-runtime` with the `host` feature) into `extension/vendor/`;
- `npm run build:wasm:web` — the web-target `rpt-runtime` into
  `extension/runtime/wasm/`, then the runtime build (`npm --prefix runtime run
  build`) emits the `@rpt-studio/runtime` bundle in `extension/runtime/dist/`;
- `npm run compile` — host + webview bundles and both typechecks.

Both wasm scripts run the npm `wasm-opt -Oz` pass
(`extension/scripts/optimize-wasm.mjs`): wasm-pack's bundled binaryen 117
crashes on these modules, so the `wasm-opt` devDependency is used instead. The
raw wasm-pack output keeps a large function-name section and unoptimized code;
`-Oz` removes both without changing the wasm-bindgen ABI.

The raw commands (what the scripts run):

```sh
wasm-pack build crates/rpt-import-wasm --target nodejs --release \
  --out-dir ../../extension/vendor/rpt-import --out-name rpt-import
```

```sh
wasm-pack build crates/rpt-runtime-wasm --target web --release \
  --out-dir ../../extension/runtime/wasm --out-name rpt-runtime
npm --prefix extension/runtime run build
```

Note: if a standalone rustc shadows the rustup shim on PATH (builds fail with
"can't find crate for `core`" on wasm32), prepend the rustup bin directory
(e.g. `C:\devbin\cargo\bin`) to `PATH` so the pinned toolchain in `rust-toolchain.toml`
wins.