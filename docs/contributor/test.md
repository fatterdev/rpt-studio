# Test

Run the verification chain from the worktree before every commit. Use generous
timeouts for the browser tests (600–1800 s).

## The chain

```sh
cargo test
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p rpt-import-core --test fidelity

cd extension
npm ci
npm run build:wasm
npm run build:wasm:web
npm run compile
npm test
node scripts/test-canvasBrowser.mjs
node scripts/test-webviewA11y.mjs
node scripts/test-previewBrowser.mjs
node scripts/test-doctrine.mjs
npm run test:ui          # real VS Code UI smoke (Linux: xvfb-run -a npm run test:ui)
```

For a release candidate also run `npm run package`, `npm run test:budget` and
`npm run test:perf`; the performance baseline and its refresh/CI policy are in
[PERFORMANCE.md](../PERFORMANCE.md).

## Gates that must stay green

| Gate | What it proves |
|---|---|
| `crates/rpt-import-core/tests/fidelity.rs` | Zero `Open` rows on the pinned corpus (no baseline) |
| `extension/scripts/test-doctrine.mjs` | Zero occurrences of the retired doctrine vocabulary |
| `extension/scripts/test-i18n.mjs` | Every catalog has both languages; no missing keys |
| `extension/scripts/test-contributions.mjs` | Commands, menus, walkthrough links and NLS keys resolve |
| `extension/scripts/test-onboarding.mjs` | Every host error has a recovery action; no raw error bypass |
| `extension/scripts/test-docs.mjs` | User/contributor docs and links exist; limitations/migration cover the contract |
| `extension/scripts/test-diagnostics.mjs` | The diagnostics bundle is redacted and carries no report content |
| `extension/scripts/test-hostLog.mjs` | Levels, closed event names, lazy formatting and log redaction |
| `extension/scripts/test-crashReport.mjs` | Crash reporting is default-off, local-only and redacted |
| `extension/scripts/test-reproducibleManifest.mjs` | ZIP content hash, deterministic repack and manifest comparison |
| `extension/scripts/test-redaction.mjs` | One shared helper covers the ledger, diagnostics and the log/MCP surfaces |
| `extension/scripts/test-webviewSecurity.mjs` | Strict CSP on all four panels; no remote code or unsafe sink |
| `extension/scripts/test-hostBoundary.mjs` | Closed, bounded webview messages; unknown key, oversized payload and traversal negatives |
| `extension/scripts/test-noNetwork.mjs` | No network API in the runtime/importers/MCP; the runtime sample ships Paged.js locally (D020 / WP37) |
| `crates/rpt-core/tests/container_guards.rs` | The `.rptz` failure-mode matrix is typed |
| `crates/rpt-core/tests/container_mutation.rs` | Bounded mutation fuzz: no panic, typed errors, capped allocation |
| `extension/scripts/test-webviewA11y.mjs` | Zero critical axe violations on the real bundles |
| `extension/scripts/test-keyboardJourney.mjs` | Tab order, focus visibility and live announcements beyond axe |
| `extension/scripts/test-userCopy.mjs` + `test-hostCopy.mjs` | Copy rules: relative paths, no internal jargon, no command ids in prose |
| `extension/scripts/test-perf.mjs` (`npm run test:perf`) | The recorded time/memory baseline: cold start, canvas render/re-chunk, large open/save, HTML/PDF, peak RSS (1.15x/1.10x ratchet; `--ci` on runners) |
| `extension/scripts/ui-smoke/ui-smoke.mjs` (`npm run test:ui`) | Real VS Code host surfaces: Build All, Bundle/Verify, dirty text/custom-editor saves, Logs → Go to block, cancel/progress (Linux CI under Xvfb) |

## Targeted runs

```sh
cd extension
node scripts/test-ir.cjs
node scripts/test-reportset.cjs
node scripts/test-import.cjs
node scripts/test-exporters.cjs
node scripts/test-runtime.cjs
node scripts/test-mcp.cjs
node scripts/test-diagnostics.mjs
node scripts/test-hostLog.mjs
node scripts/test-crashReport.mjs
node scripts/test-reproducibleManifest.mjs
node scripts/test-redaction.mjs
node scripts/test-webviewSecurity.mjs
node scripts/test-hostBoundary.mjs
node scripts/test-noNetwork.mjs
node scripts/test-keyboardJourney.mjs
npm run test:ui -- --scenario=props   # one UI scenario (props, legacy, warn, cancel, authoring)
```

The Rust security matrix runs from the repository root:

```sh
cargo test -p rpt-core --test container_guards
cargo test -p rpt-core --test container_mutation -- --nocapture
```

The browser tests load the **real** bundles from `webview/dist/` and
`runtime/dist/` and use Puppeteer. The browser cache is present on the
development machine; a clean CI runner downloads Chromium or skips the browser
suite with a documented note (the CI policy is PR7's deliverable).

The UI smoke launches a real VS Code Extension Development Host with
Playwright-core. Set `VSCODE_EXECUTABLE` to use an installed VS Code; otherwise
`@vscode/test-electron` downloads `VSCODE_VERSION` (default 1.151.0). Linux needs
`xvfb-run -a npm run test:ui`. The scenarios and environment variables are in
[`extension/scripts/ui-smoke/README.md`](../../extension/scripts/ui-smoke/README.md).

## Clippy baseline

The workspace is clean under `cargo clippy --workspace --all-targets -- -D
warnings` with no item-level exceptions (see [docs/CI.md §3](../CI.md)). Do not
weaken the gate: fix a warning; an item-level exception is a last resort and
needs a documented rationale. A new warning in your change is a failure.

## What each layer covers

- **Rust tests** — IR validation, importer fidelity, exporter output, runtime
  HTML/PDF parity, container codec and data-model parsing.
- **Node tests** — pure host modules (canvas ops, loss ledger, reportset forms,
  diagnostics, copy) and the wasm facades.
- **Browser E2E** — the real designer/preview bundles with Paged.js, drag,
  resize, text editing, zoom, the precision layer and the accessibility tree.
- **axe** — WCAG A/AA on the four webview bundles; zero critical violations.
- **Keyboard journey** — tab order, focus visibility, menu focus return and the
  import/loss/preview announcements.
- **Doctrine/fidelity** — the coverage contract and the vocabulary gate.

## Troubleshooting a red gate

- **axe** — read the violation id and target; fix the markup or the label, never
  the rule.
- **keyboard journey** — the failing step names the element and the expected
  tab stop; check the DOM order and the `tabIndex` values.
- **i18n** — a missing key is reported as `key:en` or `key:it`; add both sides.
- **docs** — the failing link is printed with the source page; fix the path.
- **diagnostics/redaction** — a leaked secret or a missing section is printed by
  name; redaction is applied by the shared `extension/src/redaction.ts` helper.
- **fidelity** — an `Open` row is a defect with a catalog id; do not add a
  baseline.
