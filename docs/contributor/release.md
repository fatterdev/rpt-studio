# Release

Release engineering (the CI matrix, the draft release workflow, the dependency
policy and the changelog procedure) is owned by the CI/release work package.
This page is the contributor-facing checklist and the pointers; the normative
policy lands with that work package (see
[docs/PACKAGING.md](../PACKAGING.md) for the current artifact record).

## Rules

- No push and no marketplace publish without an explicit request.
- No version bump as part of a feature work package.
- One work package = one commit, only after the full chain in [Test](test.md)
  is green.
- Never commit build artifacts (wasm, `dist/`, `node_modules`, `.vsix`, logs).
- The release manifest records the commit, the toolchain versions, the lockfile
  inputs, the build command and the artifact hashes (including the
  timestamp-free VSIX content hash); it is not a place for secrets. See
  [docs/OBSERVABILITY.md](../OBSERVABILITY.md).

## Checklist

The exact commands and the observed clean-profile result are in
[docs/PACKAGING.md §6](../PACKAGING.md#6-release-checklist). In short:

1. Clean tree + full verification chain ([Test](test.md)).
2. `cd extension && npm run package` — production bundles + `.vsix`.
3. `npx --yes @vscode/vsce ls --tree` — audit the shipped file list.
4. `npm run test:budget` — enforce the size budgets.
5. `npm run test:perf` — enforce the time/memory baseline
   ([PERFORMANCE.md](../PERFORMANCE.md)); three consecutive green runs.
6. Install the `.vsix` on a clean profile (separate settings and extensions
   directories), open a neutral reportset (file, folder and packed forms).
7. Upgrade, uninstall and reinstall on the same profile.
8. Draft the release; do not publish without approval.

## Versioning

- The extension follows semver; the IR has its own `schemaVersion`
  (`"2"` today). A breaking IR change bumps `schemaVersion`, not the extension
  patch.
- Readers accept `"0"`, `"1"` and `"2"` and migrate older documents in memory;
  producers write `"2"` only. An unknown version is refused loudly.
- The `.rptz` `containerVersion` is independent of the IR version.
- See [Migration notes](../MIGRATION.md) and
  [docs/formats/rpts-v2.md §3](../formats/rpts-v2.md).

## Rollback and hotfix

- Keep the previous `.vsix` and the previous tag; reinstalling it is the
  rollback path.
- A hotfix is a normal work package on a branch from the released commit, with
  the same chain and a new patch version.
- Do not rewrite published history; do not force-push.

## What ships

The `files` allowlist in `extension/package.json` is the policy. The current
artifact is 40 files (extension bundle, MCP server, schema, three node wasm
facades, web runtime, four webview bundles, walkthrough, README/CHANGELOG,
licenses, icons). Development files, tests, source maps, lockfiles and
`node_modules` are absent. See [docs/PACKAGING.md](../PACKAGING.md).
