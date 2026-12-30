# AI-assisted import

The legacy importers lower every construct they can and record the rest in the
loss ledger. The AI-assisted import flow closes the remaining gap
autonomously: it reads the v2 document, its open losses, the validation and
render diagnostics and (optionally) the layout-parity diff against the original
`.rpt`, proposes **v2-native edits**, validates and renders every candidate on
a scratch copy, and keeps only improvements. The whole session is auditable.

The flow is implemented once in `extension/src/aiImport.ts` (vscode-free) and
exposed through four surfaces that share it:

- **CLI**: `node extension/dist/ai-import.cjs <input> [options]`
- **MCP tool**: `assisted_import_report` (see [MCP.md](MCP.md))
- **VS Code command**: `rpt-studio: AI-Assisted Import (resolve losses automatically)…`
- **Tests / libraries**: `runAssistedImport`, `createHeuristicProvider`,
  `OpenAiCompatibleProvider`, `HeuristicThenModelProvider`

## Why v2 makes this work

The flow sends the **semantic view** (and the canonical definition when it
fits the brief) to the provider: semantic node ids, inline `data`/`repeat`/
`condition`/`hideWhen`/`totalId`, frames, roles, labels, notes, fields and
sources. Proposed edits are the same constructs a human designer or an MCP
agent edits — no banded vocabulary, no second format, no placeholder
patching. Every candidate is checked by the Rust core (`validate_report`,
`recompute_grid`) and the runtime (`render_to_html`, `render_layout`) before it
can be accepted.

## Loop

1. **Import** the legacy report (Crystal, RDL, JRXML, BIRT, FRX, MRT or REPX)
   into the v2 IR. For Crystal reports the new import-wasm
   `source_context(bytes)` export provides the decoded source facts the IR
   intentionally does not carry: formula bodies, source object geometry and
   the subreport inventory.
2. **Evaluate** the document: validation findings, a deterministic sample
   render (warnings/errors), the layout snapshot, open vs out-of-scope losses,
   and an optional layout check (`--layout-tool`, `rpt-studio.ai.layoutTool`).
   The objective is a lexicographic cost: validation errors, render errors,
   open losses, layout penalty, warnings.
3. **Propose** through an `AiProvider`:
   - `heuristic` — deterministic offline solver (default; no network);
   - `openai` — any OpenAI-compatible `/chat/completions` endpoint (local
     llama.cpp or a remote gateway; `RPT_STUDIO_AI_BASE_URL`,
     `RPT_STUDIO_AI_MODEL`, `RPT_STUDIO_AI_API_KEY`, or the
     `rpt-studio.ai.*` settings);
   - `heuristic+openai` — deterministic repairs first, then the model for the
     remaining findings.
4. **Apply** on a clone. Supported actions:
   - `resolveLoss` with a capability patch (`binding`, `filter`, `visibility`,
     `format`, `style`, `chart`, `crosstab`, `barcode`, `param`, `groupKey`)
     or the audited **`edit`** patch (`{kind:"edit", summary, ops:[{op:
     "set"|"add"|"remove", path:"/json/pointer", value?}]}`) for losses with no
     single capability patch (for example `loss.kind.image` or
     `loss.kind.subreport`);
   - `mergePatch` (RFC 7386 over `layout`/`meta`/`document`/`pageSetup`/
     `fields`/`dataSources`/`totals`);
   - `setNodeNotes`;
   - `edit` (the same JSON-pointer edits, without a loss row).
5. **Gate** the candidate: validation errors reject it; `recompute_grid`
   repairs stale grid frames; the candidate is rendered and layout-checked; it
   is accepted only when its cost is strictly lower than the current state.
   Rejected rounds feed their findings back into the next round's brief.
6. **Finalize**: canonical v2 text, sealed `.rptz`, `loss-ledger.md`,
   `import-report.json` and `ai-import-report.json` (initial/final summaries,
   every round's actions/outcome/findings, resolved losses, remaining open
   losses, provider metadata, timestamps).

## Loss resolution and decisions

- `outOfScope` rows (`loss.data.connections`, `loss.font.pdf`,
  `loss.kind.foreign`, …) are expected host-owned boundaries: the flow never
  touches them and the provider prompt states so explicitly.
- An `Open` row is removed only through `resolveLoss`. The applied patch (or
  the exact JSON-pointer `edit`) is recorded in the document's `decisions[]`
  with the occurrence id/catalog id/source ref, so the ledger projection and
  re-import replay treat it exactly like a human resolution
  (`decisionState` = `applied`, replay on re-import).
- `edit` patches are real document changes: the heuristic solver annotates
  empty-subreport placeholders, adds a positioned placeholder at the source
  frame of an unsupported picture, and translates the common Crystal formula
  shapes (null-guarded time formatting, `Chr()` booleans, `orarioMinore`/
  `orarioMaggiore` time picks) to compiling Rhai bindings. The model provider
  can write any other Rhai script, node patch or JSON-pointer edit; scripts are
  compile-gated with `compile_expr` before acceptance.

## Deterministic heuristic solver

`buildHeuristicProposal(ir, request)` handles the common real-corpus loss
families offline:

| Loss | Repair |
|---|---|
| `loss.formula.text-first-field` | Translates the decoded Crystal formula body from `source_context` to Rhai (`format_value`, `is_nil`, `chr`, time arrays) and resolves with a `binding` patch after a compile check |
| `loss.kind.subreport` | Finds the `[subreport: …]` placeholder and records an `edit` patch annotating it (label + notes) as an intentional empty-subreport placeholder |
| `loss.kind.image` | Annotates an existing placement, or adds a positioned text placeholder at the source object's frame (mapped to the matching section role) so the layout keeps the original footprint |

## CLI

```bash
# build once (extension/)
npm run compile

# deterministic offline repair
node dist/ai-import.cjs ..\samples\rdl\order-summary.rdl --out out\assisted

# local OpenAI-compatible endpoint
node dist/ai-import.cjs report.rpt --out out\report \
  --provider heuristic+openai \
  --base-url http://127.0.0.1:8080/v1 --model <model> --rounds 4

# with layout parity as the acceptance objective
node dist/ai-import.cjs report.rpt --out out\report \
  --provider openai --layout-tool ..\target\release\rpt-layout-parity.exe
```

Options: `--out`, `--id`, `--provider`, `--base-url`, `--model`, `--api-key`,
`--rounds`, `--layout-tool`, `--json`. Inputs may be legacy reports or an
existing `.rpts`/`.rptz` (the loop then works on the document's own losses and
findings). Outputs: `<id>.rpts`, `<id>.rptz`, `loss-ledger.md`,
`import-report.json`, `ai-import-report.json`.

## VS Code

- Command **rpt-studio: AI-Assisted Import (resolve losses automatically)…**
  opens a legacy report, runs the flow and writes the file form
  (`<stem>/<stem>.rpts`), ledger, import report and AI audit report, then opens
  the designer.
- Settings: `rpt-studio.ai.provider` (`heuristic` | `openai` |
  `heuristic+openai`), `rpt-studio.ai.baseUrl` (default
  `http://127.0.0.1:8080/v1`), `rpt-studio.ai.model` (default `qwen3.8-27b`),
  `rpt-studio.ai.maxRounds` (default 4), `rpt-studio.ai.layoutTool` (optional
  path to `rpt-layout-parity`).
- The extension host never sends data unless the user selects an
  OpenAI-compatible provider; the default heuristic provider is fully offline.

## Security and privacy

- Provider calls happen only in the selected model mode and only contain the
  serialized brief (semantic view, definition if small, losses, diagnostics,
  source context, layout issues) passed through the shared redaction helper;
  no secrets, no report bytes beyond that brief, no telemetry.
- The MCP tool confines `sourcePath` to the workspace, refuses unsupported
  extensions, validates the report id and refuses to overwrite an existing
  reportset unless `overwrite: true`. It writes one canonical form (file or
  sealed, never both).
- Candidate acceptance is gated by the Rust core and runtime; a provider
  cannot write an invalid document, a non-compiling script, or remove an
  out-of-scope loss.
