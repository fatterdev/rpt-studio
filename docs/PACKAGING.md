# Packaging, artifact inventory and size budgets

Status: **PR6 complete** (2026-11-19). This document is the release-candidate
record: what ships, what it weighs, which size experiments were kept or
rejected, and how to refresh the budget.

## 1. Build order

The artifact is reproducible from a clean tree with the locked toolchain:

```sh
cd extension
npm run bootstrap       # npm ci here + npm ci in runtime/ (both lockfiles)
npm run build:wasm      # node facades: import, export, runtime (host feature)
npm run build:wasm:web  # web runtime facades + runtime/dist package
npm run compile         # host + webview bundles + typecheck (development maps)
npm test                # full suite
npm run package         # rebuilds wasm, cleans dist, production bundles, VSIX
npm run test:budget     # size gate
```

`npm run package` is self-contained: `prepackage` installs the runtime
subpackage from its lockfile, then the script runs both wasm builds,
`package:assets` (clean `dist/` + `webview/dist/`, copy `LICENSE`/`NOTICE`,
esbuild `--production`, webview `--production`) and `vsce package` from the
locked devDependency. It does not require a pre-built tree (only `npm ci` in
`extension/` or `npm run bootstrap`).

Prerequisites: Node 20+, Rust 1.92+ with the `wasm32-unknown-unknown` target,
`wasm-pack` 0.15. The `wasm-opt` binary comes from the `wasm-opt` npm
devDependency (Binaryen 132); the size pass is `-Oz` (see §5).

## 2. What ships (40 files)

The `files` allowlist in `extension/package.json` is the packaging policy.
`.vscodeignore` was removed: vsce 4 rejects a manifest that carries both, and an
allowlist is the stronger guarantee against a stray development file.

```text
package.json, package.nls.json, package.nls.it.json
README.md, CHANGELOG.md, LICENSE.txt, NOTICE, THIRD-PARTY-NOTICES.md
assets/icon.png, assets/icons/rpt-studio.svg
walkthrough/*.md (5)
dist/extension.js, dist/mcp-server.cjs, dist/ir-schema-v2.json
vendor/rpt-import/{package.json, rpt-import.js, rpt-import_bg.wasm}
vendor/rpt-export/{package.json, rpt-export.js, rpt-export_bg.wasm}
vendor/rpt-runtime/{package.json, rpt-runtime.js, rpt-runtime_bg.wasm}
runtime/dist/{index.js, pageTokens.js, rpt-runtime.wasm}
webview/dist/{designer,preview,props,losses}.{js,css}
```

Deliberately absent: `node_modules`, lockfiles, source maps, `.gitignore` files,
`*.d.ts`, `scripts/`, `src/`, `webview/src/`, `runtime/wasm/`,
`webview/patchPagedjs.mjs`, local `.vsix` files, logs, and the duplicate
`webview/dist/runtime-wasm.wasm`.

`engines.vscode` is `^1.140.0`. Activation is auto-generated from the
contributions; the custom editor registers
`onCustomEditor:rptStudio.designerEditor` (verified on a clean profile, §6).

### Runtime wasm architecture

| Copy | Target | Ships | Consumer |
|---|---|---|---|
| `vendor/rpt-runtime/rpt-runtime_bg.wasm` | nodejs + `host` | yes | extension host (`createRequire`, synchronous migrate/validate/write/container commands) |
| `runtime/dist/rpt-runtime.wasm` | web | yes | designer and preview webviews (host posts its webview URI) **and** `bundleRuntime` (reads the same bytes) |
| `runtime/dist/paged.polyfill.js` | browser | yes | `bundleRuntime` only (the offline sample's Paged.js 0.4.3; D020 / WP37) |
| `runtime/wasm/*` | web | no | build input, gitignored |
| `webview/dist/runtime-wasm.wasm` | — | **removed** | it was the same web build; the webview build now stubs the package's `?url` import and the panels point at `runtime/dist` |

The two shipped copies are different targets (nodejs CommonJS glue vs web ESM
glue), so they cannot be merged. The third copy was pure duplication and is
gone (2.41 MB raw, ~0.86 MB in the VSIX).

### Build all (D020 / WP38)

`rpt-studio.buildAll` scans `[build] root` (default `.`), skips `[build] skip`
and the core build folders, blocks on duplicate `meta.name` output ids, and
writes `export/site/<id>/` per report (the runtime bundle, optional `<id>.pdf`)
plus `export/site/index.html`. A broken reportset is skipped with a summary;
cancellation stops between reports.

## 3. Baseline and final sizes

Measured on the PR6 worktree, Windows x64, Node 26.13, Rust 1.100, wasm-pack
0.15, Binaryen 132. `MiB` is 1,048,576 bytes; the VSIX tool reports MiB.

| Artifact | Baseline | Final | Delta |
|---|---:|---:|---:|---:|
| `.vsix` | 14,157,849 (13.50 MiB, 198 files) | **3,696,023 (3.52 MiB, 40 files)** | **−10,461,826 (−73.9%)** |
| `vendor/rpt-import_bg.wasm` | 3,010,661 | 2,766,735 | −243,926 (−8.1%) |
| `vendor/rpt-export_bg.wasm` | 852,771 | 853,022 | +251 (single-pass build order, §5) |
| `vendor/rpt-runtime_bg.wasm` | 2,690,534 | 2,442,281 | −248,253 (−9.2%) |
| `runtime/dist/rpt-runtime.wasm` | 2,411,271 | 2,160,005 | −251,266 (−10.4%) |
| `webview/dist/designer.js` | 2,513,032 | 866,766 | −1,646,266 (−65.5%) |
| `webview/dist/preview.js` | 1,105,195 | 565,350 | −539,845 (−48.8%) |
| `webview/dist/props.js` | 1,279,367 | 245,678 | −1,033,689 (−80.8%) |
| `webview/dist/losses.js` | 1,321,590 | 272,849 | −1,048,741 (−79.3%) |
| `webview/dist/*.css` (4) | 42,977 | 35,956 | −7,021 (−16.3%) |
| `dist/extension.js` | 236,025 | 235,444 | −581 (−0.2%) |
| `dist/mcp-server.cjs` | 71,037 | 70,990 | −47 (−0.1%) |
| `dist/ir-schema-v2.json` | 49,931 | 49,931 | 0 |
| `runtime/dist/index.js` | 11,220 | 10,528 | −692 (−6.2%) |

The VSIX compression is why the wasm savings (≈0.74 MB raw across four modules)
do not translate one-for-one into the package; the packaging dedupe (≈9.7 MB
compressed) and the webview minification (≈2.1 MB compressed) dominate.

## 4. Size experiments

Every experiment ran on copies or a temporary edit; only kept changes were
committed. "Full suite" means `cargo test`, the extension `npm test` (37
scripts + browser E2E + axe) and the doctrine/fidelity gates; targeted tests
are named where a full run was not needed for a rejection.

### 4.1 Packaging (kept)

| Experiment | Measured effect | Test result | Decision |
|---|---|---|---|
| Remove `runtime/node_modules/**` from the artifact | 33.99 MB raw / 8.83 MB compressed; VSIX 14.16 → 5.33 MB | full suite (build-time only) | kept |
| Remove `runtime/package-lock.json` | 14.05 KB raw | full suite | kept |
| Remove `webview/patchPagedjs.mjs` (build plugin) | 2.3 KB raw | full suite | kept |
| Dedupe the webview runtime wasm copy | 2.41 MB raw / ~0.86 MB compressed | `npm test` incl. canvas/preview browser E2E and axe | kept |
| Production webview build (minify, no maps) | JS 6.22 MB → 1.95 MB; maps 9.99 MB never shipped | full suite against the production bundles | kept |
| Clean `dist/` + `webview/dist/` before packaging | removes stale maps and the old wasm copy | `vsce ls` = 40 files | kept |
| `files` allowlist (replace `.vscodeignore`) | 198 → 40 files | `vsce ls` audit | kept |
| Single-pass `-Oz` (scope by build) | export +251 bytes vs the accidental second pass; reproducible sizes | builds repeat byte-identically | kept |

### 4.2 Binaryen flag matrix (rejected)

Measured on `rpt-runtime` (web raw 4,974,543; `-Oz` = 2,160,005):

| Flags | Size | Delta | Decision |
|---|---:|---:|---|
| `-Oz` (baseline) | 2,160,005 | — | **kept** |
| `--strip-dwarf` | 2,160,005 | 0 | redundant |
| `--strip-debug` | 2,160,005 | 0 | redundant |
| `--strip-producers` | 2,159,878 | −127 | noise |
| `--dae-optimizing` | 2,159,814 | −191 | noise |
| `--coalesce-locals` | 2,159,925 | −80 | noise |
| `--vacuum` | 2,160,005 | 0 | redundant |
| `--gufa` | 2,161,687 | +1,682 | regressed |
| `--simplify-locals` | 2,160,639 | +634 | regressed |
| `-Oz --converge` | 2,158,455 | −1,550 (−0.07%) | 2× time; noise |
| `-O3` / `-O4` / `-Os` | 2,289,929 / 2,286,353 / 2,249,916 | +6.0% / +5.8% / +4.2% | regressed |
| `-Oz --all-features` | 2,040,172 | −119,833 (−5.5%) | **rejected**: emits `stringref`/`return_call`; Node 20.9 fails to compile (`invalid value type 'stringref'`) |
| `-Oz --enable-gc` | 2,039,134 | −120,871 (−5.6%) | **rejected**: emits `call_ref` + `stringref`; same compile failure |

Conclusion: `-Oz` already runs the size passes this binaryen build applies;
extra flags are noise or regressions. The only large win needs wasm features
outside the supported engine baseline, so it is rejected.

### 4.3 `wasm-snip` (rejected)

`wasm-snip` 0.4.0 (installed for the measurement) cannot parse the wasm-bindgen
output:

```text
error: failed to parse code section
  caused by found type anyref
```

The tool predates reference types; there is no size number to keep. Rejected.

### 4.4 Rhai features (kept)

The sandbox exposes the documented Rhai subset. Measured one feature at a time
on the web runtime (`-Oz`):

| Feature set | Size | Delta vs 2,411,271 baseline | Test result | Decision |
|---|---:|---:|---|---|
| `decimal` (baseline) | 2,411,271 | — | full suite | — |
| `+ no_position` | 2,386,748 | −24,523 (−1.0%) | full suite | kept |
| `+ no_module` | 2,367,929 | −43,342 (−1.8%) | full suite | kept |
| `+ no_custom_syntax` | 2,397,991 | −13,280 (−0.6%) | full suite | kept |
| `+ no_closure` | 2,360,040 | −51,231 (−2.1%) | full suite | kept |
| `+ no_time` | 2,396,704 | −14,567 (−0.6%) | full suite | kept |
| `+ only_i64` | 2,298,241 | −113,030 (−4.7%) | full suite | kept |
| `+ no_index` | — | — | compile error (`rhai::Array` absent) | rejected |
| `+ no_object` | — | — | compile error (`rhai::Map` absent) | rejected |
| `+ no_function` | — | — | compile error (`set_max_call_levels` absent) | rejected |
| `+ no_optimize` | 2,363,689 | −47,582 (−2.0%) | targeted | rejected: disables the compile-time optimizer used by importers |
| `+ unchecked` | — | — | compile error (sandbox setters absent) | rejected |

Kept set: `decimal, no_closure, no_custom_syntax, no_module, no_position,
no_time, only_i64` → **2,160,005 (−251,266, −10.4%)** on web, and −248,253 on
the node runtime, −243,926 on the import wasm. `cargo test` (all workspace test
binaries), the fidelity gate and the full extension suite are green.
`no_position` drops line/column from Rhai diagnostics; the message and the
typed diagnostic code remain. The expression docs never promised modules,
custom syntax, closures, multiple integer widths or `timestamp()`; the
function catalog still resolves through the runtime's own date/time natives.

### 4.5 serde_json / rust_decimal / chrono (rejected)

| Experiment | Size delta | Test result | Decision |
|---|---:|---:|---|---|
| `serde_json` without `preserve_order` | −19,483 (−0.9%) | `rpt-core` canonical writer test `writers_are_stable_and_emit_the_optional_registries` **fails** | rejected |
| `serde_json` without `arbitrary_precision` | −26,544 (−1.2%) | money would pass through binary64; `loss.numeric.f64` is a closed loss (D014) | rejected on semantics |
| `rust_decimal` `default-features = false, features = ["std"]` | +646 | no win | rejected |
| `chrono` `alloc` instead of `std` | −42 | no win (noise) | rejected |

### 4.6 Rust profile (no change)

Measured on the web runtime with the kept Rhai features:

| Profile | Size | Delta | Decision |
|---|---:|---:|---:|---|
| current (`opt-level="z"`, fat LTO, CGU 1, `panic="abort"`) | 2,160,005 | — | **kept** |
| `+ strip = "symbols"` | — | — | build fails (`wasm-bindgen` cannot validate the stripped module) |
| `+ strip = "debuginfo"` | 2,160,005 | 0 | no effect |
| `opt-level = "s"` | 2,624,191 | +464,186 | rejected |
| `lto = "thin"` | 2,159,560 | −445 | noise |
| `lto = false` | 2,158,617 | −1,388 (−0.06%) | noise; gives up LTO |
| `codegen-units = 16` | 2,416,748 | +256,743 | rejected |

### 4.7 Structural options (rejected)

| Option | Measured cost | Decision |
|---|---:|---|---|
| `host` feature on the node runtime | **+282,276 bytes (11.6%)** | kept: the extension host needs migrate/validate/write/container synchronously; a second host-only module would still ship and add bytes |
| PDF writer (`rpt_runtime_core::pdf`) | ~25.9 KB shallow (twiggy) | rejected: intertwined with the shared layout; a second module cannot lazy-load a synchronous `renderToPdf` |
| Barcode/QR (`barcode` + `qrcode`) | ~26.6 KB shallow (QR 14.9 KB) | rejected: same reason; PDF needs barcodes too |
| Chart / crosstab / gauge / sparkline | 44.1 / 33.1 / 32.4 / 18.6 KB shallow | rejected: not large enough to justify an API split |

Twiggy measures shallow code size; the wasm-opt-optimized modules are smaller.
No functionality was removed to hit a number.

### 4.8 Bundle-level

| Experiment | Size delta | Test result | Decision |
|---|---:|---:|---|---|
| webview `charset: "utf8"` | −174 bytes (designer) | full suite | kept |
| host `charset: "utf8"` | −664 bytes (extension.js) | full suite | kept |
| `legalComments: "none"` | −1,535 bytes (0.18%) | full suite | rejected: strips dependency license headers; `LICENSE`/`NOTICE`/`THIRD-PARTY-NOTICES.md` ship instead |
| `legalComments: "external"` | same JS size + `.LEGAL.txt` files | — | rejected: extra files, no win |
| source maps in production | 9.99 MB of maps | — | rejected: dev-only; production `sourcemap: false` |
| esbuild minify (host) | already on | — | kept |

## 5. Budget policy

`extension/budgets.json` records the last deliberate `measured` value (PR6,
refreshed by PR8 and PR12) and a `budget` of `ceil(measured * 1.05)` for every artifact
the gate measures: the VSIX, the
three node wasm modules, the web runtime wasm, the four webview JS bundles,
the CSS total, the webview dist total, the host bundles, the runtime glue and
the schema. The gate also fails on stale entries, missing artifacts and
artifact-hygiene violations (a `.map` or a duplicate `.wasm` in a shipped
directory).

```sh
cd extension
npm run package
npm run test:budget
```

The gate prints measured vs budget and the headroom; it exits non-zero on any
overage. Deliberate regression proof (PR6): lowering the `vsix` budget from
3,880,825 to 3,511,221 in a scratch copy made the gate report
`vsix 3696023 3511221 -184802 (-5.3%) OVER BUDGET` and exit 1; the committed
budget was not changed.

This file is the single **size** record. Time and memory budgets (cold start,
canvas render/re-chunk, large reportset open/save, HTML/PDF render, peak RSS)
are PR9's gate: `npm run test:perf`, policy and baseline in
[PERFORMANCE.md](PERFORMANCE.md). The two gates are separate on purpose — a
size change is reviewed against bytes, a timing change against the recorded
machine baseline.

Refresh only after an intentional size change, in the same commit that
explains it:

```sh
npm run package
node scripts/test-bundleBudget.mjs --write
```

**PR8 refresh (2026-11-20).** The host message boundary
(`extension/src/webviewMessages.ts`, the closed/bounded schema every webview
message passes before it can mutate the IR or write a file) is host-only code:
the measured `host.extension` bundle grew from 235,444 to 258,582 bytes
(+23,138, +9.8%). The VSIX itself stayed inside its PR6 budget (3,709,231 vs
3,880,825). The baseline was refreshed with the documented `--write` path at
the PR8 measured values + 5% headroom; the gate still fails on any overage and
on stale/missing entries, and no artifact budget was loosened beyond the
recorded measurement.

**PR12 refresh (2026-11-20).** The structured logger, diagnostics bundle
builder and crash-file module are host-only code: `host.extension` grew from
258,582 to 272,896 bytes (+14,314, +5.5%) and `host.mcp` from 72,866 to 74,590
bytes (+1,724, +2.4%). The VSIX is 3,715,072 bytes (41 files) and stays inside
its budget (3,894,693). Only the `host.extension` baseline was refreshed, to
286,478 (the measured value + 5%); every other budget is unchanged.

**0.3.0 refresh (2026-12-30).** The 0.3.0 host-side features (AI-assisted
import, project workspaces, persistent batch runs, mapping and formula
commands, and sidebar layouts) grew `host.extension` from 344,154 to 519,451
bytes (+50.9%) and `host.mcp` from 75,180 to 102,703 bytes (+36.6%); the VSIX is
4,016,618 bytes (46 files). The baseline was refreshed with the documented
`--write` path at the Linux CI measured values + 5% headroom (version 0.3.0);
no artifact budget was loosened beyond the recorded measurement.

`--budgets <file>` measures against an alternate baseline (the regression
proof above). PR7 wires `test:budget` into CI after `npm run package`.

## 6. Release checklist

Exact commands (Windows; the same flags work on macOS/Linux):

```sh
# 1. Clean build + gates
cd extension
npm run bootstrap
npm run build:wasm
npm run build:wasm:web
npm run compile
npm test
cd ..
cargo test
cargo fmt --check
cargo test -p rpt-import-core --test fidelity
# clippy: the workspace is warning-free; do not add new warnings
cargo clippy --workspace --all-targets -- -D warnings

# 2. Package + audit + budget
cd extension
npm run package
npx --yes @vscode/vsce ls --tree
npm run test:budget

# 3. Clean-profile install (separate settings and extensions)
code --user-data-dir <tmp>/ud --extensions-dir <tmp>/ext \
  --install-extension extension/rpt-studio-0.0.1.vsix
code --user-data-dir <tmp>/ud --extensions-dir <tmp>/ext \
  --list-extensions --show-versions

# 4. Upgrade / uninstall / reinstall
code ... --install-extension rpt-studio-0.0.2.vsix --force   # upgrade
code ... --list-extensions --show-versions                   # 0.0.2
code ... --uninstall-extension fatterdev.rpt-studio          # none
code ... --install-extension rpt-studio-0.0.1.vsix           # 0.0.1

# 5. Open a neutral reportset (folder, container, sealed)
code --user-data-dir <tmp>/ud --extensions-dir <tmp>/ext \
  --new-window <workspace>
code ... --reuse-window <workspace>/folder/report.rpts
```

Observed on 2026-11-19 (VS Code 1.146.0, clean profile):

| Step | Result |
|---|---|
| install 0.0.1 | `Extension 'rpt-studio-0.0.1.vsix' was successfully installed.` |
| list | `fatterdev.rpt-studio@0.0.1` |
| install 0.0.2 `--force` | successfully installed; list = `@0.0.2` |
| uninstall | successfully uninstalled; list = none |
| reinstall 0.0.1 | successfully installed; list = `@0.0.1` |
| open `folder/report.rpts` | exthost log: `ExtensionService#_doActivateExtension fatterdev.rpt-studio, activationEvent: 'onCustomEditor:rptStudio.designerEditor'`; zero errors |
| `container.rpts/container.rpts`, `sealed.rptz` | placed in the smoke workspace; the container/sealed host paths are covered by `npm test` (reportset forms, `.rptz` load) and the manual checklist step |

Re-run on 2026-12-16 (VS Code 1.151.0, clean profile, `0.1.0` with
`engines.vscode ^1.140.0`): install, list (`fatterdev.rpt-studio@0.1.0`) and
uninstall green. Dev-host activation on the same VS Code: opening
`report.rpts` activated `fatterdev.rpt-studio` with
`onCustomEditor:rptStudio.designerEditor` and logged no extension errors. The
interactive Build All/Verify/Logs clicks remain the manual step below.

The committed UI smoke (`extension/scripts/ui-smoke/`, `npm run test:ui`) drives
the real Extension Development Host and covers clean Build All, Bundle/Verify,
dirty text and custom-editor saves (Props edit, legacy promotion), preview
Logs → Go to block, and Build All cancel/progress. CI runs it on Linux under
Xvfb with a cached VS Code download; see [CI.md](CI.md).

The designer/preview **visual** check in the clean profile is still a manual
step: the UI smoke drives the real host but does not compare screenshots. The
automated functional proof is the real-bundle browser E2E:
`node scripts/test-canvasBrowser.mjs`, `node scripts/test-previewBrowser.mjs`,
`node scripts/test-webviewA11y.mjs`. Do not claim an automated UI check that was
not run.

## 7. Known risks

- The budget baseline is platform-dependent at the byte level for the wasm
  modules (Rust/wasm-bindgen toolchain); the CI matrix (PR7) must refresh it
  per platform or compare against the same toolchain image.
- `wasm-opt` `-Oz` is not idempotent; the build scopes each pass to one target
  group so the shipped bytes are reproducible from a clean tree.
- The `host` feature costs 11.6% of the node runtime; splitting it needs an
  async host API and a second module, which is a larger change than PR6.
- `no_position` trades line/column in Rhai errors for ~1% of the wasm; the
  typed diagnostic code and message remain.
- `@vscode/vsce` is a devDependency now; the package script uses the locked
  binary instead of `npx --yes` (no network at release time).
