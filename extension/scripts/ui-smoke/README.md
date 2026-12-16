# UI smoke driver

End-to-end smoke of the D020 host surfaces against a real VS Code Extension
Development Host. It uses Playwright-core's Electron support and
`@vscode/test-electron` for a deterministic VS Code build.

## Run

```bash
cd extension
npm run test:ui                 # Windows / macOS
xvfb-run -a npm run test:ui     # Linux (no display)
```

Prerequisites: the extension must be built (`npm run build:wasm`,
`npm run build:wasm:web`, `npm run compile`). The driver checks the artifacts
and fails with the exact missing paths.

Useful environment variables:

| Variable | Meaning |
|---|---|
| `VSCODE_EXECUTABLE` | Use an installed VS Code instead of downloading one |
| `VSCODE_VERSION` | Download a specific VS Code version (default `1.151.0`) |
| `UI_SMOKE_KEEP=1` | Keep the temporary profile of a failed scenario |

Single scenario:

```bash
node scripts/ui-smoke/ui-smoke.mjs --scenario=props
```

## Scenarios

| Scenario | Covers |
|---|---|
| `authoring` | clean Build All (site/index/summary), Bundle Runtime, Verify, dirty text editor prompt/save/target, preview Logs stages |
| `props` | custom-editor Props edit → Build All Save and Build → canonical file persisted, site built |
| `legacy` | `report.rpts` legacy promotion to the canonical workspace file, Build All re-scan |
| `warn` | warning fixture (`value.missing`) → preview Logs → Go to block selects the field |
| `cancel` | 60 reportsets → progress notification → Cancel → partial-build summary |

## CI

`.github/workflows/ci.yml` runs the suite on `ubuntu-latest` under Xvfb after
the browser E2E step, with `extension/.vscode-test` cached. The other OSes run the
deterministic suites; the UI smoke is Linux-only to keep the matrix cost bounded
(the driver is platform-neutral and can run locally on Windows/macOS).
