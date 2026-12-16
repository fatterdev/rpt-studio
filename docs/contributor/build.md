# Build

## Prerequisites

- Node 24.14+ and npm (the `wasm-opt` 2.x dev dependency requires it).
- Rust 1.92+ with the `wasm32-unknown-unknown` target.
- `wasm-pack` 0.15.
- The `wasm-opt` binary comes from the `wasm-opt` npm devDependency
  (Binaryen 132); no global install is needed.
- A desktop VS Code or Cursor 1.140+ for manual smoke tests.

The locked toolchain is in `rust-toolchain.toml`. The extension and runtime
lockfiles are committed; use `npm ci`, not `npm install`, for a reproducible
tree.

## Bootstrap

```sh
cd extension
npm run bootstrap       # npm ci here + npm ci in runtime/
```

## Build the wasm facades

```sh
npm run build:wasm      # node targets: import, export, runtime (host feature)
npm run build:wasm:web  # web runtime + @rpt-studio/runtime package
```

The generated wasm packages and the webview/runtime bundles are **build
artifacts**. They are not tracked in git; a fresh clone builds them with the
steps above.

## Build the extension

```sh
npm run compile         # esbuild host + webview bundles, then typecheck both
```

`npm run compile` writes `dist/extension.js`, `dist/mcp-server.cjs`,
`dist/ir-schema-v2.json` and the four webview bundles under `webview/dist/`.
Source maps are on in development builds; production packaging turns them off.

Useful scripts:

| Script | Effect |
|---|---|
| `npm run watch` | Rebuild the host bundle on change |
| `npm run build:webview` | Rebuild the webview apps only |
| `npm run build:runtime` | Rebuild the `@rpt-studio/runtime` package |
| `npm run assets:capture` | Refresh the screenshots in `assets/` |
| `npm run package` | Clean production build + `.vsix` |
| `npm run test:budget` | Enforce the artifact size budgets |
| `npm run test:perf` | Enforce the time/memory baseline (`-- --update` refreshes it; `-- --ci` is the portable runner mode) |

## Rust workspace

```sh
cargo build --workspace
cargo test
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
```

The workspace is warning-free under the clippy gate (PR7); add no new
warnings. See [Test](test.md) for the current baseline note.

## Packaging

`npm run package` is self-contained: it installs the runtime subpackage from
its lockfile, rebuilds both wasm targets, cleans `dist/` and `webview/dist/`,
runs the production bundles and calls `vsce package` from the locked
devDependency. The allowlist in `extension/package.json` is the packaging
policy; `.vscodeignore` was removed because vsce 4 rejects a manifest with both.

What ships and what it weighs: [docs/PACKAGING.md](../PACKAGING.md).

## Development host

F5 (`.vscode/launch.json` at the repo root, “Run rpt-studio extension”) starts
the Extension Development Host. On Windows, F5 can abort the dev host's
extension host right after launch (exit code 134, before any extension code
runs — an upstream js-debug attach bug,
[microsoft/vscode#336233](https://github.com/microsoft/vscode/issues/336233)).
Retry, use **Ctrl+F5**, or launch from the CLI with
`--inspect-extensions=9333` and the attach configuration.
