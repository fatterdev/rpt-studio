# Contributor guide

This guide is for people building, testing and releasing rpt-studio. Product
decisions live in [`docs/`](../); start with [docs/PRODUCT.md](../PRODUCT.md) and
[docs/ARCHITECTURE.md](../ARCHITECTURE.md).

| Page | What it covers |
|---|---|
| [Build](build.md) | Prerequisites, bootstrap, wasm, bundles, packaging |
| [Test](test.md) | The verification chain, gates and targeted tests |
| [Release](release.md) | Release checklist, versioning and the no-push rule |
| [Architecture pointers](architecture.md) | Where the IR, importers, exporters, runtime and MCP live |

## Repository layout

```text
crates/                     Rust workspace (compiled to WASM)
  rpt-core/                 IR types + validation
  rpt-import-core/ -wasm/   Legacy → IR importers
  rpt-export-core/ -wasm/   IR → template exporters
  rpt-runtime-core/ -wasm/  .rpts → HTML/PDF client engine
  rpt-model-core/           Neutral data model (D019)
extension/                  VS Code extension host, commands, webviews
  webview/                  Designer canvas + Paged.js preview
  runtime/                  @rpt-studio/runtime npm package
docs/                       Specs, decisions, user and contributor docs
samples/                    Neutral fixtures only
```

## Ground rules

- **One work package, one commit.** Run the full verification chain before the
  commit; the message is `Complete WPn (D014): …` or the PR-specific message.
- **No push, no marketplace publish, no `git config` changes.**
- **Coverage or error.** Every catalogued construct is closed end to end or
  `OutOfScope` for one of the four external boundaries. `Open` is a defect.
  Keep `crates/rpt-import-core/tests/fidelity.rs` and
  `extension/scripts/test-doctrine.mjs` green.
- **No telemetry, no network calls, no secrets in logs or docs.**
- **Neutral fixtures only.** No customer names, internal ERP modules or
  proprietary reports in the repository.

## Where to start

1. Read [docs/PRODUCT.md](../PRODUCT.md) and [docs/DECISIONS.md](../DECISIONS.md)
   for the mission and the closed decisions.
2. Build the workspace with [Build](build.md).
3. Run the chain in [Test](test.md) once before changing anything.
4. Pick an open item from [docs/ROADMAP.md](../ROADMAP.md); the verification
   chain and the one-commit-per-change cadence are in [Test](test.md).
