# CI and dependency policy

Status: **PR7 complete**. Workflows live in `.github/workflows/ci.yml` and
`.github/workflows/release.yml`. This document is the policy of record for the
matrix, the lint/dependency/secret gates and the documented exceptions.

## 1. Jobs and what runs where

| Job | Runner | Commands |
|---|---|---|
| `rust` | Ubuntu, Windows, macOS | `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test`; `cargo test -p rpt-import-core --test fidelity`; `cargo test -p rpt-core --test container_guards`; `cargo test -p rpt-core --test container_mutation -- --nocapture` |
| `extension` | Ubuntu, Windows, macOS | Rust + `wasm32-unknown-unknown`; `npm run bootstrap`; `npm run build:wasm`; `npm run build:wasm:web`; `npm run compile`; `npm run test:ci` |
| `extension` (Linux only) | Ubuntu | Chromium install; `xvfb-run … npm run test:browser`; Electron libs; `xvfb-run … npm run test:ui`; `npm run package`; `npm run test:budget`; upload the `.vsix` |
| `perf` | Ubuntu | Rust + `wasm32-unknown-unknown`; `npm run bootstrap`; `npm run build:wasm`; `npm run build:wasm:web`; `npm run package:assets`; Chromium install; `npm run test:perf -- --ci` |
| `policy` | Ubuntu | `cargo deny check licenses advisories bans sources`; gitleaks; `npm audit --omit=dev` (extension and runtime) |

The fidelity gate is a hard zero-`Open` gate on the pinned corpus; the doctrine
gate (`node scripts/test-doctrine.mjs`) is part of `test:ci` and `npm test`.

### Browser runner support

The real-browser checks (`test-canvasBrowser.mjs`, `test-previewBrowser.mjs`,
`test-webviewA11y.mjs`) run on **Linux only**, under `xvfb-run`, against the
Puppeteer-managed Chromium. Windows and macOS runners do not provide Xvfb, and
the canvas/preview assertions are calibrated against the Linux Chromium font
and layout baseline; running them on a different renderer would produce a
second baseline that this repository does not maintain. The happy-dom canvas
E2E (`test-canvasE2E.mjs`) and the rest of the suite run on all three OSes.
This is a documented runner limitation, not a silent skip: the same browser
scripts run locally on Windows (PR6/PR7 verification) and can be run on macOS
with a display.

`npm test` remains the **full** local suite. CI uses the split:

- `npm run test:ci` - everything except the three real-browser checks, plus
  `scripts/test-suiteParity.mjs`;
- `npm run test:browser` - the three real-browser checks.

`test-suiteParity.mjs` fails when the union of `test:ci` and `test:browser`
does not equal `npm test`, so a new test cannot silently stay out of CI.

### UI smoke runner

`npm run test:ui` (`extension/scripts/ui-smoke/`) launches a real VS Code
Extension Development Host with Playwright-core and drives the workbench,
command palette, QuickPick, notifications, the canvas and the preview. It covers
clean Build All, Bundle/Verify, dirty text and custom-editor saves (including the
legacy promotion), preview Logs → Go to block, and Build All cancel/progress.
The Linux job runs it under `xvfb-run` with the Electron runtime libraries and a
cached `@vscode/test-electron` VS Code 1.151.0; Windows/macOS run the
deterministic suites. The release workflow runs the same step before packaging,
so a draft release is built only after the UI smoke passes. The driver is
platform-neutral and runs locally on Windows/macOS with `VSCODE_EXECUTABLE` (see
[extension/scripts/ui-smoke/README.md](../extension/scripts/ui-smoke/README.md)).

### Performance job

The `perf` job is a single `ubuntu-latest` job, not a matrix entry, so it adds
no OS-matrix time. It builds the node/web wasm and the production host/webview
bundles, installs the cached Puppeteer Chromium and runs
`npm run test:perf -- --ci`. CI mode enforces **portable** rules: every timing
`<= max(absolute ceiling, recorded gate x 8)`, memory
`<= max(2048 MB, recorded peak x 3)`, HTML/PDF byte-determinism within the run,
the recorded PDF page count and a non-empty HTML document. It does not enforce
the local 1.15x ratchet (the runner is not the recorded machine) and does not
compare exact output hashes. The full policy, the baseline and the
deliberate-regression proof are in [PERFORMANCE.md](PERFORMANCE.md).

### Caching

| Cache | Key | Contents |
|---|---|---|
| Cargo | `rust-<os>` / `wasm-<os>` via `Swatinem/rust-cache` | registry, git checkout, `target/` |
| npm | `actions/setup-node` cache | both `package-lock.json` files |
| wasm-pack | `wasm-pack-<os>-0.15.0-<Cargo.lock hash>` | downloaded `wasm-bindgen`/`wasm-opt` payloads |
| Puppeteer | `puppeteer-linux-<extension lock hash>` | Chromium download (Linux browser job) |
| VS Code UI smoke | `vscode-ui-linux-1.151.0` | `extension/.vscode-test` download (Linux UI smoke) |

`Cargo.lock` and the two npm lockfiles are the cache keys; a dependency change
invalidates the relevant cache.

## 2. Local equivalents

Run from the repository root unless noted:

```sh
cargo test
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p rpt-import-core --test fidelity
cargo test -p rpt-core --test container_guards
cargo test -p rpt-core --test container_mutation -- --nocapture
cargo deny check licenses advisories bans sources
cd extension
npm run bootstrap
npm run build:wasm
npm run build:wasm:web
npm run compile
npm test                 # full suite, including the real-browser checks
npm run test:ci          # CI split without the real-browser checks
npm run test:browser     # the three real-browser checks
npm run test:ui          # UI smoke (real VS Code; Linux needs xvfb-run)
npm run package
npm run test:budget
npm run test:perf        # local ratchet; three consecutive green runs
npm run test:perf -- --ci  # what the CI perf job enforces
npm audit --omit=dev --audit-level=high
npm --prefix runtime audit --omit=dev --audit-level=high
cd ..
gitleaks detect --source . --no-git --redact --config .gitleaks.toml
```

`cargo-deny` is not a repository dependency: install it with
`cargo binstall cargo-deny` (or `cargo install --locked cargo-deny`). The CI
policy job pins 0.22.0. gitleaks 8.30.1 is the scanned version.
`cargo-cyclonedx` is likewise release-only: install it with
`cargo binstall cargo-cyclonedx` (or `cargo install --locked
cargo-cyclonedx`); the release workflow pins 0.5.10.

GitHub Actions cannot execute locally; the workflows are validated with a YAML
parser and the equivalent commands above are run on the worktree.

## 3. Clippy policy

The gate is `cargo clippy --workspace --all-targets -- -D warnings`. At the
start of PR7 the workspace produced **457** warnings across `rpt-core`,
`rpt-import-core`, `rpt-export-core`, `rpt-runtime-core`, `rpt-runtime-wasm`
and the tests. PR7 fixed them (machine-applicable `cargo clippy --fix` plus
manual edits) and left 31 item-level `#[allow(...)]` exceptions for long
signatures (`too_many_arguments`) and the three `open_enum!` defaults
(`derivable_impls`). Those 31 exceptions have since been removed: the long
signatures now group their arguments into private context structs, and
`open_enum!` forwards per-variant attributes so `#[default]` derives. The gate
now passes with **no item-level exceptions**: there is no `#[allow(clippy::…)]`
anywhere under `crates/`, no crate-level or workspace-level allow list and no
raised threshold in `clippy.toml`.

Rules: fix a warning rather than allow it. An item-level exception is a last
resort: it needs a comment on the item and a row in this section, which is the
tracking record and must shrink when a signature is grouped. There are
currently no documented exceptions, so there is no table. Do not add a global
allow or lower the lint level.

## 4. Dependency policy

`deny.toml` is the Rust policy:

- **licenses**: Apache-2.0, MIT, MPL-2.0 (the `rpt-rs` decoder), BSD-2-Clause,
  Zlib, Unicode-3.0, CC0-1.0, Unlicense, 0BSD and the Apache LLVM exception;
- **sources**: crates.io plus the pinned
  `https://github.com/MrSrsen/rpt-rs` git source; unknown registries and git
  sources are denied;
- **bans**: duplicate transitive versions are warnings (they are visible in
  the log); wildcard requirements are allowed only in the workspace manifest,
  where `Cargo.lock` pins the resolved graph;
- **advisories**: one documented exception.

| Advisory | Crate | Decision |
|---|---|---|
| `RUSTSEC-2026-0543` | `chrono` | Unmaintained, not a vulnerability; no safe upgrade exists. `chrono` is the date parser/arithmetic engine in `rpt-expr`. Tracking: replace it with `jiff`/`time` in a dedicated work package; re-review at every release. |

The npm gate is `npm audit --omit=dev --audit-level=high` in both
`extension/` and `extension/runtime/`. The shipped bundles are built from
`devDependencies` (React, Paged.js, esbuild output), so the full audit is
reviewed manually at release time as well; the blocking CI gate is the
production-dependency audit requested by the production plan.

The full audit currently reports four **build/test-only** findings across the
two lockfiles (three distinct packages; `esbuild` appears in both), none of
them in the shipped runtime: `happy-dom` (high, GHSA-834v-8h66-3h79 /
CVE-2026-33943), `esbuild` (moderate, GHSA-67mh-4wv8-2f99), and `minimatch`
via `@vscode/vsce` (moderate, GHSA-g3hv-75wg-m249). They are recorded here as
known dev-tool findings; the fixes are major upgrades (`happy-dom` 21,
`esbuild` 0.28, the vsce/minimatch line) and are scheduled in the monthly
dependency refresh rather than force-upgraded inside a release work package.
Re-check this list at every release; the production gate stays clean.

**Update cadence.** Lockfiles are refreshed monthly in a dedicated change
(`cargo update`, `npm update`), with the full matrix and the release manifest
re-run. Security advisories are triaged within 7 days. The Rust toolchain and
wasm-pack are reviewed monthly; wasm-pack stays on the 0.15.x line until the
release workflow and byte budgets are re-baselined. GitHub Actions are pinned
to full-length commit SHAs (with the release tag in a trailing comment) and
updated weekly by Dependabot; see §9.

**Exception process.** Rust: add an `ignore` entry to `deny.toml` with
`id`, `reason` and a tracking reference, and add it to the table above. npm:
there is no ignore file; a temporary suppression must be a reviewed CI change
with the advisory id, the affected package, the reachability argument and a
tracking issue, removed as soon as a patched version exists. No exception is
silent, and every exception is re-reviewed at release time.

## 5. Secret scan

`gitleaks detect --source . --no-git --redact --config .gitleaks.toml` scans
the working tree (default rules) with two allowlists:

- generated output and local build trees (`node_modules`, `target`,
  `extension/vendor`, `dist`, `release`, `.vsix`, `.wasm`, `.git`);
- the intentional `Password=`/`Pwd=` redaction fixtures in
  `extension/scripts/test-lossLedger.cjs`, `crates/rpt-import-core/tests/fidelity.rs`,
  `crates/rpt-import-core/src/v2build.rs` and the documentation that quotes
  the redaction contract.

The policy job runs the scan on a clean checkout before any build creates
output. The redaction tests remain in the normal suite, so a change that stops
redacting fails CI twice.

## 6. Release workflow

The tag-driven workflow builds the VSIX, the wasm bundles, the license
inventory, the release manifest and the CycloneDX SBOM (Rust via
`cargo cyclonedx`, npm via `npm sbom`; `extension/scripts/releaseSbom.mjs`),
validates the manifest with
`extension/scripts/verifyReproducibleBuild.mjs --check`, uploads them as
artifacts, and creates a **draft** GitHub release. It never publishes to a
marketplace. The manifest and the SBOM are attached to the draft beside the
VSIX and the wasm bundles. The checklist, semver policy, changelog generation,
rollback/hotfix procedure and support matrix are in [RELEASING.md](RELEASING.md);
the observability/reproducibility policy is
[OBSERVABILITY.md](OBSERVABILITY.md). The security audit is
[SECURITY.md](SECURITY.md).

## 7. Not covered by CI

- Marketplace publish, signing, notarization and credentials: manual, out of
  scope until explicitly requested.
- The proprietary real-corpus probe: local only (the neutral pinned corpus is
  the CI gate).
- The per-PR matrix does not generate the SBOM: the release workflow does
  (PR8), and the local equivalent is
  `node extension/scripts/releaseSbom.mjs --out release/sbom`. PR7's license
  inventory (`release/licenses.json`) and the manifest remain the third-party
  license and reproducibility records.
- Windows/macOS real-browser E2E: documented above; the local scripts are the
  same.
- Byte-exact size budgets on Windows/macOS: wasm output is toolchain- and
  platform-sensitive; `npm run package` + `test:budget` run on the Linux
  release baseline. A budget change must be refreshed there.
- The absolute performance baseline (PR9): recorded on the local workstation;
  the CI `perf` job runs the portable `--ci` mode (generous ceilings and
  invariants), not the local 1.15x ratchet.
- The VSIX container bytes are not byte-reproducible across clean builds
  because ZIP entries carry file mtimes. The release manifest records the
  timestamp-free `contentHash` and `repackedSha256` for the VSIX and
  `verifyReproducibleBuild.mjs` compares those; the raw `sha256` of every other
  artifact must match exactly. The deterministic store-only repack is available
  with `--repack` when a byte-identical container is required.

## 8. Residual risks

- macOS arm64 needs a `wasm-opt` binary from the npm package; if the package
  does not publish that target, the macOS extension job fails loudly rather
  than skipping the size pass.
- The Rust and npm caches can mask a stale lockfile; `npm ci` and
  `--locked`-style reproducibility checks remain the source of truth.
- The advisory database is fetched at policy-job time; a new advisory can turn
  the job red without a code change, which is the intended behavior.

## 9. GitHub Actions supply chain and CodeQL

The public repository settings enforce the policy that the workflows declare:

- **Actions allowlist.** Only actions owned by GitHub (`actions/*`,
  `github/*`) and the three reviewed third-party actions are allowed:
  `dtolnay/rust-toolchain`, `Swatinem/rust-cache` and
  `taiki-e/install-action`. All other actions are blocked at the repository
  level, including actions added later by a fork or a pull request.
- **Full-SHA pins.** Every `uses:` in `.github/workflows` is pinned to a
  full-length commit SHA; the release tag is kept in a trailing comment for
  readability. The repository setting "Require actions to be pinned to a
  full-length commit SHA" rejects any workflow that uses a tag or a branch.
  `dtolnay/rust-toolchain` is pinned to a commit on its `master` history and
  selects the toolchain explicitly with `with: toolchain: stable`, because the
  action otherwise derives the toolchain from the ref name.
- **Dependabot.** `.github/dependabot.yml` updates the `github-actions`
  ecosystem weekly and groups the updates into one PR. It rewrites both the
  SHA and the trailing version comment; the full CI matrix is the gate.
- **Default workflow permissions.** `GITHUB_TOKEN` is read-only by default,
  and Actions cannot create or approve pull requests. A job opts in to the
  minimum additional scope it needs (`contents: write` for the draft release,
  `pages: write`/`id-token: write` for Pages).
- **Fork pull requests.** Workflows from outside contributors require
  maintainer approval before they run.
- **CodeQL.** `.github/workflows/codeql.yml` runs advanced setup for `rust`
  (buildless), `javascript-typescript` and the GitHub Actions workflows on
  every push and pull request to `main`, plus a weekly scheduled scan. The
  query suite is `extended` (the default suite plus lower-severity and
  lower-precision security queries), declared in
  `.github/codeql/codeql-config.yml`. The Rust extractor requires `rustup` and
  `cargo`, so the job installs the stable toolchain before `init`. The config
  excludes the build outputs (`target`, `extension/vendor`, `site/dist`,
  `node_modules`) and the test/build scripts (`extension/scripts`,
  `site/scripts`) so a local build or a test fixture cannot pollute a scan.
  Advanced setup is used instead of default setup because the default-setup
  REST API does not accept `rust` as a language value; the workflow keeps all
  three languages explicit.

The settings are part of the repository configuration, not the workflow files.
A change to the allowlist or the SHA policy is a reviewed settings change, not
a code change.
