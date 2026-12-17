# Security and privacy

Status: **PR8 complete (2026-11-20)**. This is the audit evidence for the
production plan §3.5: webview CSP/no-eval, the host message boundary, the
`.rptz` guards, secret redaction, no telemetry/network, and the SBOM/license
artifacts. The policy of record for dependencies and CI is [CI.md](CI.md).

## 1. Trust boundaries

| Boundary | Untrusted side | Guard |
|---|---|---|
| Webview → extension host | Panel/editor HTML (canvas, preview, losses, props) | Closed, bounded message schemas (`extension/src/webviewMessages.ts`) before any IR mutation or write |
| Webview HTML | The extension itself | One strict CSP shell (`extension/src/webviewHtml.ts`), local scripts only |
| File → importer | Legacy `.rpt`, `.rdl`, `.jrxml`, `.rptdesign`, `.frx`, `.mrt`, `.repx`, data models | Typed import errors, size/depth guards, loss ledger (D018) |
| File → `.rptz` decoder | A sealed container from anywhere | Header/table guards, name grammar, expansion cap, checksums, future-version refusal |
| Host/MCP → logs and responses | Error text, source fragments, data-source docs | Shared redaction (`extension/src/redaction.ts`, `crates/rpt-core/src/redact.rs`) |
| Dependencies | crates.io, npm, the pinned `rpt-rs` git source | `cargo deny`, `npm audit`, gitleaks, SBOM/license report |
| CI supply chain | Third-party Actions and workflow changes | Actions allowlist, full-SHA pins, read-only default `GITHUB_TOKEN`, fork approval, CodeQL |

The runtime is a pure WASM interpreter; it has no server-side trust boundary
because it makes no network calls.

## 2. Webview CSP and no-eval

All four webview surfaces use the same shell:

| Surface | Scripts | `wasm-unsafe-eval` | Remote code |
|---|---|---|---|
| Designer (custom editor) | local `designer.js` | yes (runtime wasm) | no |
| Preview (Paged.js print surface) | local `preview.js` | yes (runtime wasm) | no |
| Losses sidebar | local `losses.js` | no | no |
| Props sidebar | local `props.js` | no | no |

The CSP is `default-src 'none'; connect-src 'none'; object-src 'none';
img-src <csp> data:; style-src <csp> 'unsafe-inline'; script-src <csp>
['wasm-unsafe-eval']; font-src <csp> data:`. `<csp>` is
`webview.cspSource` — the only allowed origin. There is no `'unsafe-eval'`, no
`'unsafe-inline'` in `script-src`, no remote `<script>`, no inline script and no
event-handler attribute. `connect-src 'none'` makes every network API
unreachable even where a bundled library carries one (Paged.js has an XHR code
path for its own resource loading). The `'wasm-unsafe-eval'` allowance exists
only because the designer/preview instantiate the local `rpt-runtime.wasm`; the
sidebar panels never load wasm and never get it.

Evidence: `extension/scripts/test-webviewSecurity.mjs` builds the exact HTML of
all four panels, asserts every directive, scans our webview sources for
`eval(`, `new Function(`, `new WebSocket(`, `XMLHttpRequest`, `sendBeacon(`,
remote dynamic import and remote `fetch`, scans the built bundles for the same
sinks except Paged.js's XHR path (blocked by `connect-src 'none'`), and pins
the one documented sample CDN reference (see §5). It runs in `npm test` and
`npm run test:ci`.

## 3. Host message boundary

Every webview → host message is validated by
`extension/src/webviewMessages.ts` before the handler runs. The schema is
closed (unknown keys are rejected) and bounded:

| Limit | Designer/editor | Sidebar panels | Preview |
|---|---:|---:|---:|
| Serialized budget | 32 MiB | 1 MiB | 4 KiB |
| Nesting depth | 32 | 16 | 4 |
| Object keys | 4096 | 512 | 16 |
| Array length | 20 000 | 2 000 | 16 |
| Single string | 24 MiB (data-URI images) | 512 KiB | 512 B |

The validator also rejects `__proto__`/`constructor`/`prototype` keys, cycles,
non-finite numbers, non-plain objects, unsupported value types and unknown
message types. The canvas op is a closed union (`insert`, `move`, `remove`,
`duplicate`, `setDataSource`, `wrap`, `setProps`, `resolveLoss`) with per-op
key sets; the command allowlist is closed (`toggleGrid`, `cycleUnit`,
`focusProps`, `importDataModel`, `chunkError`).

Path rules reuse the PR11 grammar: no `..` segment, no leading `/`, no drive
letter, no backslash, no control character and no empty segment. The rules
apply to model/field paths, node ids, parent/anchor ids, asset sources and the
`props` values that name a path (`fieldPath`, `collectionPath`, `path`,
`source`, `*Source`). A remote `https:` asset source is rejected (the IR only
supports a relative `assets/` path or a `data:` URI).

The only file write a webview can trigger is the preview's **Save PDF**, which
opens the platform save dialog; the message carries no path. The designer's
**Save** delegates to the workbench save lifecycle and the reportset path the
host resolved — never a path from the message.

Evidence: `extension/scripts/test-hostBoundary.mjs` (positive shapes for all
four panels plus unknown key, oversized payload, traversal, remote source,
deep nesting, reserved key and invalid command negatives) in `npm test` /
`test:ci`.

## 4. `.rptz` guards

The decoder is `crates/rpt-core/src/container.rs`; the normative rules are
[rptz.md §6–§7](formats/rptz.md). Every failure is a typed `ContainerError`;
nothing is guessed around.

| Failure mode | Typed error | Guard test |
|---|---|---|
| Bad/short magic | `BadMagic` | `container_guards::bad_magic_and_truncated_header_are_typed` |
| Truncated header/table | `TruncatedHeader` | same |
| Entry count 0 / 4097 | `EntryCountOutOfRange` | `entry_count_zero_and_4097_are_refused` |
| Future/zero version | `UnsupportedContainerVersion` | `future_version_and_reserved_bits_are_refused` |
| Reserved flags/byte | `ReservedBitsSet` | same |
| Name traversal / grammar / UTF-8 / 1024-byte cap | `BadEntryName` | `name_traversal_and_grammar_violations_are_refused` |
| Unknown entry | `UnknownEntry` | `unknown_and_duplicate_entries_are_refused` |
| Duplicate entry | `DuplicateEntry` | same |
| Missing `report.rpts` | `MissingEntry` | `missing_manifest_and_bad_order_are_refused` |
| Fixed-order violation | `BadEntryOrder` | same |
| Unknown codec | `UnknownCodec` | `unknown_codec_is_refused` |
| Declared expansion above 256 MiB | `EntryTooLarge` (before decompression) | `expansion_cap_is_checked_before_decompression` |
| Entry checksum / trailer checksum | `ChecksumMismatch` | `checksums_and_truncation_are_loud` |
| Truncated payload / trailer | `TruncatedPayload` / `TruncatedTrailer` | same |
| Declared size above/below the stream | `LengthMismatch` / `ExpansionExceeded` | `length_claims_must_match_the_deflate_stream` |
| Trailing bytes / concatenated stream | `TrailingBytes` | `trailing_bytes_and_invalid_compression_are_refused` |
| Invalid raw DEFLATE | `Compression` | same |
| Missing referenced asset files | `MissingFiles` | `missing_asset_files_fail_with_the_full_list` |

Two deterministic harnesses run in CI on every OS, not a nightly `cargo-fuzz`
target: a fixed-seed mutation schedule is reproducible on Ubuntu/Windows/macOS
and needs no extra toolchain.

- `crates/rpt-core/tests/container_mutation.rs` — truncation, bit flips, byte
  overwrites, insertions/deletions, pure noise and the decompression-bomb
  shapes, with a counting allocator that pins the peak allocation and a
  120-second wall-clock ceiling. A panic or an untyped rejection fails the run.
- `extension/scripts/test-fuzzImporters.cjs` — the same decoder through the
  vendored wasm facades plus the seven importers and the neutral data-model
  parsers; it asserts typed failures and a bounded RSS/time budget.

The CI `rust` job runs the guard matrix and the mutation harness explicitly
(`cargo test -p rpt-core --test container_guards` and `--test
container_mutation -- --nocapture`); `test-fuzzImporters.cjs` is part of
`test:ci`.

## 5. Secret redaction

One TypeScript helper (`extension/src/redaction.ts`) backs every serialized
surface the extension owns. It replaces connection-string values
(`Data Source=`, `Server=`, `Initial Catalog=`, …), the whole `Password=` /
`Pwd=` / `token=` / `secret=` fragment, JSON/YAML/ini credential keys,
`Authorization:` / `Bearer` tokens, `scheme://user:password@host` userinfo and
PEM private keys. Redaction is idempotent. The Rust helper
(`crates/rpt-core/src/redact.rs`) applies the same producer-side rules to the
import path and to every loss source anchor/payload (`LossEntry::new`,
`with_payload`, `with_message`), so a secret cannot reach the `.rpts`, the
`.rptz` manifest or the loss ledger in the first place.

| Surface | Guard | Test |
|---|---|---|
| `.rpts` data-source docs and loss payloads | Rust helper at the producer (`v2build`, `LossEntry`) | `crates/rpt-import-core/tests/fidelity.rs::connection_secrets_never_reach_the_file_or_the_ledger` |
| `.rptz` manifest | Byte-identical to the `.rpts`; the producer already redacted | same + `test-reportset.cjs` pack/unpack |
| `loss-ledger.md` projection | Shared TS helper on every string | `test-lossLedger.cjs` + `test-redaction.mjs` |
| Diagnostics bundle | Shared TS helper on every dynamic value; no report bytes, sample data or loss `payload` | `test-diagnostics.mjs` + `test-redaction.mjs` |
| Diagnostics bundle folder (PR12) | Same helper on every file; `manifest.json` states the exclusions and hashes | `test-diagnostics.mjs` |
| Host output channel / `console` logs | `redactForLog` (redacts + flattens + bounds) | `test-redaction.mjs` structural scan |
| Structured host log (PR12) | `hostLog.ts` uses `redactForLog` on every field value; no full paths beyond the active reportset | `test-hostLog.mjs` + `test-redaction.mjs` |
| Local crash file (PR12) | `crashReport.ts` uses `redactSecrets` + a known-path scrub; default off; local only | `test-crashReport.mjs` |
| MCP stderr logs | `redactForLog` | `test-redaction.mjs` structural scan |
| MCP tool responses | `redactSecrets` on the serialized JSON | `test-mcp.cjs` (query, `.rpts` and definition resource) |
| MCP text resources | `redactSecrets` on definition/semantic-view/node text | `test-mcp.cjs` |
| Diagnostics bundle / clipboard | `diagnosticsMarkdown` | `test-diagnostics.mjs` |

Raw source bytes are never logged: the importers report a typed code and a
message, and the diagnostics bundle reads only the loss audit fields (never
`payload`, node ids or asset bytes). The binary `reports://{id}/artifact`
resource serves the reportset bytes the caller already has; it is not a log or
a response projection, and the producer-side redaction already applied when
the file was written.

The WP11 `Password=` / `Pwd=` tests remain the first gate and stay green; the
shared helper removes the key spelling too, so those assertions keep their
meaning.

## 6. No telemetry, no network

The runtime and importers are pure WASM: bytes/JSON in, HTML/PDF/IR out. There
is no analytics, update check, remote font/asset load or persistence. Crash
reporting is local-only and opt-in (`rpt-studio.crashReporting`, default off):
the handler writes a redacted Markdown file under the extension storage and
never sends it. The Rust workspace has no HTTP client crate and no
`std::net`/`tokio::net`; `@rpt-studio/runtime` has no runtime npm dependency.

Evidence: `extension/scripts/test-noNetwork.mjs` scans the Rust sources, the
shipped runtime/MCP/import/diagnostics TypeScript surfaces, the Cargo manifests
and the runtime package manifest on every `npm test` / `test:ci` run.

Two precise caveats:

- The generated `export/runtime/` **bundle** ships Paged.js locally
  (`paged.polyfill.js`); its `index.html` sample has no remote script and runs
  with no network access. An explicit `[bundle] pagedjs = "cdn"` in
  `rpt-studio.toml` restores the jsDelivr script for a host that prefers it; the
  test pins the default to zero remote scripts and the engine import to local.
  `renderToHtml`, `renderToPdf` and `loadBytes` never fetch Paged.js either way;
  `renderToPdf` is byte-direct.
- The browser wasm-bindgen glue loads the sibling `rpt-runtime.wasm` from the
  same origin (the webview resource origin in the extension). That is a local
  asset load, not a network service call; the webview CSP allows only the
  webview origin. Node/SSR hosts pass the bytes directly.

## 7. SBOM and license artifacts

The release workflow produces, in addition to `release/licenses.json` and
`release/release-manifest.json`:

| Artifact | Generator |
|---|---|
| `release/sbom/rust/*.cdx.json` | `cargo cyclonedx --format json --spec-version 1.5` (one CycloneDX BOM per workspace crate) |
| `release/sbom/npm-extension.cdx.json` | `npm sbom --sbom-format cyclonedx --package-lock-only` in `extension/` |
| `release/sbom/npm-runtime.cdx.json` | `npm sbom --sbom-format cyclonedx --package-lock-only` in `extension/runtime/` |
| `release/sbom/sbom-manifest.json` | the artifact inventory (relative path, bytes, sha256) |
| `release/sbom/README.txt` | the generator inventory and the command lines |

`extension/scripts/releaseSbom.mjs` orchestrates the generators and writes the
inventory; the release workflow runs it before the artifact upload and adds
`release/sbom/**` to the draft release. The npm BOMs include the full lockfile
graph (the shipped webview bundles are built from `devDependencies`); the
production-only `npm audit --omit=dev` gate stays separate. The generated files
are release artifacts, never committed. The license report (`release/licenses.json`) is
PR7's baseline and stays the third-party license inventory; the SBOM is the
machine-readable dependency graph.

## 8. Dependency and vulnerability policy

- Rust: `cargo deny check licenses advisories bans sources` (policy and the
  documented advisory exception in [CI.md](CI.md) §4).
- npm: `npm audit --omit=dev --audit-level=high` in `extension/` and
  `extension/runtime/`; the known build/test-only findings are recorded in
  [CI.md](CI.md) §4.
- Secrets: `gitleaks detect --source . --no-git --redact --config
  .gitleaks.toml`; the intentional redaction fixtures are allowlisted.
- SBOM/license artifacts are regenerated at every release; the advisory
  database is fetched at policy-job time, so a new advisory turns the job red
  without a code change (intended).

## 9. Vulnerability reporting

Report a security issue privately through the repository's security policy
(GitHub Security Advisories) or the maintainer contact in `package.json`; do
not open a public issue with exploit details. Include the extension version,
the VS Code/Cursor version, a minimal neutral fixture and the diagnostics
bundle (already redacted). Supported versions: the current minor and the
previous minor; pre-1.0 this policy is intentionally short. See
[RELEASING.md](RELEASING.md) §9.

## 10. Residual risks

- A hand-written `.rpts`/`.rptz` can contain a credential the product did not
  produce. The producer-side redaction covers importers and MCP writes; the
  ledger/diagnostics/response projections redact what they serialize. The
  binary artifact resource intentionally serves the file's bytes unchanged.
- The `.rptz` expansion cap is 256 MiB by design; a container can still make
  the decoder allocate up to that declared total. The cap and the declared-size
  allocation are pinned by the mutation harness, but a hostile 256 MiB
  container is a memory-pressure event, not a correctness failure.
- The webview boundary trusts the VS Code webview origin and the platform's
  CSP enforcement; a compromised extension host or a malicious extension in
  the same profile is outside this model.
- The runtime bundle's Paged.js is local by default; the explicit
  `[bundle] pagedjs = "cdn"` option is the only remote reference and is opt-in.
  An offline deployment leaves it unset.
- The npm advisory list contains build/test-only findings that are not in the
  shipped runtime; they are tracked in [CI.md](CI.md) §4 and re-reviewed at
  every release.
- The local crash file scrubs the user's home, the workspace root and the
  extension install folder. A stack frame from a third-party extension or a
  system library can still carry a path outside those roots; the file is local,
  opt-in and meant to be reviewed before it is attached to an issue.
