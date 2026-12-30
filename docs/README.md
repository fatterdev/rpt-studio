# Documentation

Start with the [user guide](user/README.md) if you want to build a report, or
the [contributor guide](contributor/README.md) if you want to build the
project.

## Product and architecture

- [Product & principles](PRODUCT.md) — why no bands, what neutrality means.
- [Architecture](ARCHITECTURE.md) — IR, plugins, wasm facades.
- [Decisions](DECISIONS.md) — the decision log (D001 onward).
- [Roadmap](ROADMAP.md) — phases and what is closed.
- [Known limitations](KNOWN-LIMITATIONS.md) — the four external boundaries and
  the closed `OutOfScope` shapes.

## Format and runtime

- [`.rpts` format](FORMAT.md) — the project file and its contract.
- [`formats/`](formats/README.md) — normative v2 schema, `.rptz` container,
  machine schema.
- [Runtime](RUNTIME.md) — client rendering, HTML/PDF, the offline bundle.
- [Expressions](EXPRESSIONS.md) — the Rhai engine and the alias tables.
- [MCP server](MCP.md) — the stdio JSON-RPC surface.

## Import and export

- [Import catalog](IMPORTS.md) and [import support](IMPORT-SUPPORT.md).
- [Loss catalog](LOSS-MAP.md) — the closed construct catalog (D018).
- [AI-assisted import](AI-ASSISTED-IMPORT.md) — autonomous v2-native repair
  loop over losses and findings.
- [Layout parity harness](LAYOUT-PARITY.md) — original `.rpt` (rpt-rs) vs
  converted `.rptz` (rpt-studio runtime) layout comparison.
- [Export catalog](EXPORTS.md) — Handlebars, Razor, Liquid, Vue.

## Operations

- [Project configuration](PROJECT-CONFIG.md) — `rpt-studio.toml`.
- [Security and privacy](SECURITY.md) — CSP, host boundary, redaction, SBOM.
- [Packaging](PACKAGING.md) — the VSIX, clean-profile install, release
  checklist.
- [Releasing](RELEASING.md) — tags, the draft release workflow, artifacts.
- [CI](CI.md) — jobs, the browser/UI runners and dependency policy.
- [Performance](PERFORMANCE.md) and [observability](OBSERVABILITY.md) — the
  recorded baselines and the reproducibility policy.
- [Migration](MIGRATION.md) — schema and program migrations.

## Guides

- [User guide](user/README.md) — install, first report, import, data model,
  export, print/PDF, troubleshooting.
- [Contributor guide](contributor/README.md) — build, test, release and
  architecture pointers.

> Internal planning documents (`EXECUTIVE-PLAN.md`, `REWRITE-PLAN.md`,
> `UX-ROADMAP.md`, `TODO.md`, `production/`) are not part of the public export;
> public docs reference them by name only.
