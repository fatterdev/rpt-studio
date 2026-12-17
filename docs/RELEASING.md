# Release engineering

Status: **PR7/PR12 complete**. This is the release checklist and policy of
record. The automation is `.github/workflows/release.yml`; it builds a **draft**
GitHub release and never publishes it. The observability/reproducibility policy
is [OBSERVABILITY.md](OBSERVABILITY.md).

## 1. Principles

- A release is an annotated tag `vX.Y.Z` on `main`.
- The workflow builds from the tag, runs the gates, packages the VSIX, produces
  the wasm bundles, the license inventory and the release manifest, and creates
  or updates a **draft** release. A maintainer reviews and publishes.
- No marketplace publish, signing, notarization or credential handling is
  automated. Those remain explicit maintainer actions.
- The build is reproducible from a clean tree with the locked toolchain; the
  manifest records the exact inputs and artifact hashes.

## 2. Support matrix

| Surface | Supported | Notes |
|---|---|---|
| VS Code | `^1.140.0` (minimum, `engines.vscode`) | Tested on VS Code 1.151.0 (D020 clean-profile install) |
| Cursor | Current stable Cursor built on VS Code 1.140+ | Same extension package; no separate build |
| Node.js (runtime package) | 20 LTS or newer | `@rpt-studio/runtime` is ESM; CI builds on Node 22 |
| Browsers (runtime) | Current Chrome/Edge, Firefox, Safari | WebAssembly + ES2020; the shipped web runtime is the baseline |
| OS (designer) | Windows 10/11, macOS 13+, Linux x64 | CI matrix is Ubuntu/Windows/macOS; browser E2E is Linux-baseline |
| Rust (building) | `rust-version = 1.92`, stable toolchain | `rust-toolchain.toml` pins `stable`; the manifest records the actual version |
| wasm-pack | 0.15.x | Pinned in the workflows; 0.16 needs a byte-budget re-baseline |

The extension is a single package for VS Code and Cursor; there is no
marketplace-specific build. The runtime npm package is published separately
only when explicitly requested.

## 3. Semver policy

The extension version, the `@rpt-studio/runtime` version and the Rust
workspace version move together. Pre-1.0, the minor position carries the
breaking-change signal:

| Change | Version bump |
|---|---|
| Breaking IR schema, `.rpts`/`.rptz` format, public API or exporter output contract | `0.MINOR.0` (or `MAJOR.0.0` after 1.0) |
| New exporter/importer, new IR capability that old readers can ignore, new command | `0.MINOR.0` (additive) |
| Bug fix, performance fix, docs, packaging, dependency refresh | `0.0.PATCH` |
| Security fix | Patch, or the smallest release that carries the fix |

Additive enum values keep the same `schemaVersion` and degrade to the
documented fallback; a required field, removed field or changed semantic is a
breaking change. `schemaVersion` is independent of the package version and is
documented in [FORMAT.md](FORMAT.md).

## 4. Changelog

`CHANGELOG.md` follows Keep a Changelog (`Added`, `Changed`, `Fixed`,
`Removed`, `Security`). Generate the candidate list from the previous tag:

```sh
git log --oneline --no-merges vPREVIOUS..HEAD
```

Group the entries by user-visible effect, not by commit type; keep issue/PR
references. The release workflow's `--generate-notes` produces the draft
GitHub notes from the same range; edit the draft so it matches the changelog.
Do not rewrite a published changelog entry; add a correction in the next
patch.

## 5. Release checklist

Run from the repository root on the release commit. The CI matrix is the
authority; the local chain is the pre-flight.

1. **Clean tree and version**
   - `git status --short` is empty.
   - Bump the version in `extension/package.json`, `extension/runtime/package.json`,
     the Rust workspace (`Cargo.toml`) and `CHANGELOG.md`.
   - Update the lockfiles only if a dependency changed.
2. **Full local gates**

   ```sh
   cargo test
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test -p rpt-import-core --test fidelity
   cargo deny check licenses advisories bans sources
   cd extension
   npm run bootstrap
   npm run build:wasm
   npm run build:wasm:web
   npm run compile
   npm test
   npm run package
   npm run test:budget
   npm audit --omit=dev --audit-level=high
   npm --prefix runtime audit --omit=dev --audit-level=high
   cd ..
   gitleaks detect --source . --no-git --redact --config .gitleaks.toml
   ```

3. **Manifest, license inventory and SBOM**

   ```sh
   cd extension
   mkdir -p ../release/wasm
   node scripts/releaseLicenses.mjs --out ../release/licenses.json
   node scripts/releaseManifest.mjs --out ../release/release-manifest.json \
     --licenses ../release/licenses.json --tag vX.Y.Z
   node scripts/releaseSbom.mjs --out ../release/sbom
   ```

   The SBOM generator runs `cargo cyclonedx` (install with
   `cargo binstall cargo-cyclonedx`, or `cargo install --locked
   cargo-cyclonedx`) and `npm sbom --sbom-format cyclonedx --package-lock-only`
   in both npm packages (the full lockfile graph: the shipped bundles are built
   from `devDependencies`). The generated files stay under `release/sbom/` and
   are never committed.

   Verify the manifest: `commit` is the release commit, `dirty` is `false`,
   every artifact has a sha256 and a contentHash, the aggregate `contentHash`
   matches the artifact list, and the toolchain versions match the intended
   build image:

   ```sh
   node scripts/verifyReproducibleBuild.mjs --check ../release/release-manifest.json
   ```

   For a release candidate, also run the two-clean-build proof in §8; the
   release workflow runs `--check` before it uploads the artifacts.
4. **Clean-profile install smoke** (PR6 procedure, [PACKAGING.md](PACKAGING.md) §6):
   install, list, upgrade with `--force`, uninstall, reinstall; open a neutral
   reportset folder/container/sealed form. Record the observed VS Code version.
5. **Tag and push** (maintainer only; this repository's agent policy is no
   push):

   ```sh
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   git push origin vX.Y.Z
   ```

   The `Release` workflow checks out the tag, verifies that the tag, the
   extension version, the runtime package version and the Rust workspace
   version agree, runs the Rust gates, the extension suite and the Linux UI
   smoke (`npm run test:ui` under Xvfb), packages, writes
   `release/release-manifest.json`, `release/licenses.json` and `release/sbom/`,
   uploads the artifacts and creates the draft.
6. **Review the draft** on GitHub: assets present (VSIX, wasm, manifest,
   license report, SBOM), notes match the changelog, no secrets in the
   manifest/license/SBOM artifacts. Publish manually when satisfied.
   The workflow never flips a draft to published.

### Marketplace publish (manual)

The release workflow creates a draft GitHub release; it never publishes to a
marketplace. Publishing is a separate, manual **Publish** workflow
(`.github/workflows/publish.yml`), gated by the repository variable
`PUBLISH_ENABLED=true`:

1. GitHub → Actions → **Publish** → **Run workflow**.
2. Enter the release tag (`vX.Y.Z`) and the target (`both`, `vscode` or
   `openvsx`).
3. The workflow checks that the tag, the extension version, the runtime version
   and the Rust workspace version agree, builds the VSIX from the tag and
   publishes it with the `VSCE_PAT` and `OVSX_PAT` secrets.

The same VSIX goes to both registries; there is no marketplace-specific build.
The publisher/namespace is `fatterdev`; the extension id is
`fatterdev.rpt-studio`. A published version cannot be replaced: any fix is a new
version.

## 6. Artifacts

| Artifact | Path | Consumer |
|---|---|---|
| VSIX | `extension/rpt-studio-X.Y.Z.vsix` | VS Code / Cursor install |
| Node wasm facades | `release/wasm/rpt-import_bg.wasm`, `rpt-export_bg.wasm`, `rpt-runtime_bg.wasm` | extension host / MCP server |
| Web runtime wasm | `release/wasm/rpt-runtime-web.wasm` | `@rpt-studio/runtime`, web clients |
| License inventory | `release/licenses.json` | release review, third-party notices |
| CycloneDX SBOM (Rust) | `release/sbom/rust/*.cdx.json` | dependency graph, vulnerability review |
| CycloneDX SBOM (npm) | `release/sbom/npm-extension.cdx.json`, `release/sbom/npm-runtime.cdx.json` | dependency graph, vulnerability review |
| Release manifest | `release/release-manifest.json` | reproducibility, support |
| Third-party notices | `release/THIRD-PARTY-NOTICES.md` | release review |

The VSIX is the user-facing artifact. The wasm copies are provided separately
for web clients and for integrators who do not install the VSIX.

## 7. Rollback and hotfix

**Draft release:** delete the draft (or close it) and delete the local/remote
tag only if it has not been published. Re-tag after the fix.

**Published release with a defect:**

1. Do not delete or rewrite the tag; consumers and the public history depend on
   it.
2. Create `hotfix/<issue>` from the release tag, apply the smallest fix, add a
   regression test and bump the patch version.
3. Run the full checklist; tag `vX.Y.(Z+1)`; the workflow creates a new draft;
   publish it.
4. Mark the previous GitHub release as **pre-release** (or edit its notes) and
   point users to the patch. Marketplace unpublish is a last resort: it breaks
   existing installs and should only be used for a security or legal defect,
   with the reason recorded in the release notes.
5. Merge the hotfix back into `main` (or cherry-pick it) so the next regular
   release carries it.

**Broken draft/CI:** fix the workflow or the tree and re-run the manual
dispatch with the same tag; the workflow updates the draft and replaces the
assets with `--clobber`. Never publish a draft whose manifest is `dirty` or
whose hashes do not match the uploaded files.

## 8. Reproducibility

`release/release-manifest.json` (`schemaVersion: 2`) records:

- `commit`, `describe` (tag/distance/dirty), `dirty`, `tag`, `version`;
- `platform` and the toolchain (`rustc`, `rustcHost`, `cargo`, `node`, `npm`,
  `wasm-pack`, the resolved `wasm-bindgen` and `wasm-opt`);
- `inputs`: sha256 of `Cargo.lock`, `rust-toolchain.toml` and both npm
  lockfiles;
- `buildCommand` (the exact chain);
- every shipped artifact's relative path, byte size, raw `sha256` and
  `contentHash`; the VSIX also records its `entries` count and
  `repackedSha256`;
- the aggregate `contentHash` over the sorted `path\0contentHash\n` rows.

There is no timestamp. The CI build is canonical. A local build can differ in
the VSIX **container bytes** because ZIP entries carry file mtimes; the
`contentHash` (sorted entry names + entry sha256) and the deterministic
store-only `repackedSha256` are timestamp-free, so they must match. The raw
`sha256` of every non-VSIX artifact must match exactly.

The proof for a release candidate is two clean builds of the same commit, run
sequentially (remove every generated output between runs):

```sh
cd extension
npm run bootstrap
npm run build:wasm
npm run build:wasm:web
npm run compile
npm test
npm run package
npm run test:budget
node scripts/releaseManifest.mjs --out ../release/a.json
# clean extension/vendor, runtime/wasm, runtime/dist, webview/dist, dist, *.vsix
# and repeat; write ../release/b.json
node scripts/verifyReproducibleBuild.mjs --a ../release/a.json --b ../release/b.json
```

`--a/--b` requires the same commit, toolchain, inputs, build command, platform,
dirty state and aggregate `contentHash`, the same raw `sha256` for every
non-VSIX artifact, and the same VSIX `contentHash`/`repackedSha256`. `--check
<manifest>` validates one manifest against the files on disk and its own
aggregate (the release workflow runs it before upload; `--allow-dirty` is the
pre-commit form and is never used by the workflow). `--vsix <file>` prints the
three hashes; `--repack <in> --out <out>` writes the deterministic store-only
VSIX. The full method and the event/bundle policy are in
[OBSERVABILITY.md](OBSERVABILITY.md).

## 9. Security and support

- The release job runs on a tag, with `contents: write` only to create/update
  the draft. The separate manual `Publish` workflow holds `VSCE_PAT` and
  `OVSX_PAT`, is gated by `PUBLISH_ENABLED=true`, and is never triggered by a
  push or a tag.
- Secret scanning and the dependency gates are part of CI (see [CI.md](CI.md)).
- Report a security issue privately through the repository's security policy;
  do not open a public issue with exploit details.
- Supported versions: the current minor and the previous minor receive fixes;
  older minors are best-effort. Pre-1.0 this policy is intentionally short.
