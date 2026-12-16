# Third-party notices

rpt-studio itself is licensed under the Apache License 2.0 (see `LICENSE`).
The packaged extension embeds the components below. This file lists the
principal components and their licenses; the authoritative, machine-generated
dependency inventory (SBOM) is produced by the release pipeline (PR8).

## Shipped at runtime

| Component | Version | License | Role |
|---|---|---|---|
| React | 19.3.1 | MIT | Webview UI |
| React DOM | 19.3.1 | MIT | Webview UI |
| Paged.js | 0.4.3 | MIT | Paginated print preview and the offline runtime bundle sample |
| smol-toml | 1.9.1 | BSD-3-Clause | `rpt-studio.toml` parsing (bundled into the host) |
| wasm-bindgen | 0.2.x | Apache-2.0 OR MIT | Rust → WebAssembly bindings |
| Rhai | 1.27.0 | MIT OR Apache-2.0 | Sandboxed expression engine |
| rpt-model / rpt-reader (`rpt-rs`) | 0.4.0 | MPL-2.0 | Crystal `.rpt` decoding |
| serde / serde_json | 1.x | MIT OR Apache-2.0 | IR serialization |
| chrono | 0.4.x | MIT OR Apache-2.0 | Date/time arithmetic |
| rust_decimal | 1.x | MIT | Decimal money arithmetic |
| miniz_oxide | 0.8.x | MIT OR Zlib OR Apache-2.0 | `.rptz` deflate codec |

The WebAssembly modules are compiled from the Rust workspace in `crates/`;
their transitive crates are predominantly `MIT OR Apache-2.0`, with the
`rpt-rs` crates under MPL-2.0. MPL-2.0 is file-level copyleft: the `rpt-rs`
source remains available at <https://github.com/MrSrsen/rpt-rs>, and the
compiled module is linked, not relicensed.

## Build and test tools (not shipped in the `.vsix`)

| Component | License | Role |
|---|---|---|
| esbuild | MIT | Host/webview bundling |
| TypeScript | Apache-2.0 | Type checking |
| Binaryen (`wasm-opt`) | Apache-2.0 | WebAssembly size optimization |
| Puppeteer | Apache-2.0 | Browser end-to-end tests |
| axe-core | MPL-2.0 | Accessibility tests |
| Playwright-core | Apache-2.0 | UI smoke driver (Extension Development Host) |
| `@vscode/test-electron` | MIT | UI smoke VS Code download |
| `@vscode/vsce` | MIT | VSIX packaging |

Bundled JavaScript retains the per-file legal comments emitted by esbuild;
the webview bundles are minified but not stripped of their license headers.
