// The reportset form model at the `vscode.Uri` boundary (docs/formats/rpts-v2.md
// §2.1, rptz.md §9): file (`orders.rpts`), container (`orders.rpts/orders.rpts`
// + companions), sealed (`orders.rptz`) and the read-only legacy layout
// (`<folder>/report.rpts`, `report.rptstudio.json`).
//
// The rules and the filesystem operations live in `reportsetCore.ts` (no
// `vscode` import, shared with the MCP server); this module is the vscode
// adapter: it maps `Uri` ↔ forward-slash path and implements `ReportsetFs`
// over `vscode.workspace.fs`. `.rptz` compression never happens here — the
// bytes cross the wasm facade (`coreWasm.ts`).
import * as vscode from "vscode";
import { ProjectIR } from "./ir";
import { CoreFinding } from "./coreWasm";
import {
  AddedAsset,
  NormalizeEmbeddedResult,
  NormalizeFilesResult,
  ReportsetFs,
  SAMPLE_DATA_FILENAME,
  addAssetToReportsetCore,
  canonicalConflictCore,
  embedIrCore,
  externalizeIrCore,
  loadReportsetCore,
  normalizeToEmbeddedCore,
  normalizeToFilesCore,
  packReportsetCore,
  promoteFileToContainerCore,
  readSampleDataFile,
  referencedAssetPaths,
  removeAssetFromReportsetCore,
  saveReportsetCore,
  unpackReportsetCore,
  writeSampleDataFile,
} from "./reportsetCore";
import { writeStarterReportsetCore } from "./starterReportset";
import { BuildAllConfig, findReportsets } from "./buildAll";
import {
  classifyReportsetPaths,
  PathReportsetCandidate,
  PathReportsetRef,
  ReportsetForm,
} from "./reportsetPaths";

export {
  ambiguityDeletionTargets,
  batchExportRootPath,
  classifyReportsetPaths,
  manifestTextForPack,
  projectRootPath,
  isWorkspaceRootCandidate,
} from "./reportsetPaths";
export type {
  DeletionTarget,
  LoadedManifestSelection,
  PathReportsetCandidate,
  PathReportsetRef,
  ReportsetForm,
} from "./reportsetPaths";
export { SAMPLE_DATA_FILENAME, referencedAssetPaths } from "./reportsetCore";

export interface ReportsetRef {
  id: string;
  form: ReportsetForm;
  /** Project/container folder (file/legacy: the folder containing the
   * manifest; container: the `.rpts` folder; sealed: the folder containing
   * the `.rptz`). */
  root: vscode.Uri;
  /** The `.rpts` manifest (file/legacy/container); undefined for sealed. */
  manifest?: vscode.Uri;
  /** The `.rptz` (sealed); undefined otherwise. */
  sealed?: vscode.Uri;
  /** True when the `.rpts` form is legacy `<folder>/report.rpts`. */
  legacy?: boolean;
}

export interface ReportsetCandidate extends ReportsetRef {
  error?: string;
  ambiguous?: { rpts: vscode.Uri; sealed: vscode.Uri };
}

export interface LoadedReportset {
  ref: ReportsetRef;
  ir: ProjectIR;
  /** The exact manifest text read from disk or from the `report.rpts` entry.
   * The packer preserves it byte-for-byte when no designer edit occurred. */
  manifestText: string;
  /** Reportset-relative path -> base64 bytes, ready for render options. */
  assets: Record<string, string>;
  /** Parsed `sample-data.json` when the reportset carries one. */
  sampleData?: unknown;
  /** Migration warnings from the v2 reader. */
  warnings: CoreFinding[];
  migrated: boolean;
}

export interface SaveReportsetResult {
  /** The canonical ref after a save (a legacy save promotes to the file form). */
  ref: ReportsetRef;
  written: vscode.Uri;
}

function uriOf(path: string): vscode.Uri {
  return vscode.Uri.file(path);
}

function pathRef(ref: ReportsetRef): PathReportsetRef {
  return {
    id: ref.id,
    form: ref.form,
    rootPath: ref.root.fsPath,
    manifestPath: ref.manifest?.fsPath,
    sealedPath: ref.sealed?.fsPath,
    legacy: ref.legacy,
  };
}

function uriRef(ref: PathReportsetRef): ReportsetRef {
  return {
    id: ref.id,
    form: ref.form,
    root: uriOf(ref.rootPath),
    manifest: ref.manifestPath ? uriOf(ref.manifestPath) : undefined,
    sealed: ref.sealedPath ? uriOf(ref.sealedPath) : undefined,
    legacy: ref.legacy,
  };
}

/** `vscode.workspace.fs` as the shared reportset filesystem boundary. */
const vscodeFs: ReportsetFs = {
  async readFile(path) {
    return vscode.workspace.fs.readFile(uriOf(path));
  },
  async writeFile(path, bytes) {
    await vscode.workspace.fs.writeFile(uriOf(path), bytes);
  },
  async mkdir(path) {
    await vscode.workspace.fs.createDirectory(uriOf(path));
  },
  async readdir(path) {
    const entries = await vscode.workspace.fs.readDirectory(uriOf(path));
    return entries.map(([name, type]) => ({
      name,
      directory: (type & vscode.FileType.Directory) !== 0,
    }));
  },
  async stat(path) {
    try {
      const stat = await vscode.workspace.fs.stat(uriOf(path));
      return { directory: (stat.type & vscode.FileType.Directory) !== 0 };
    } catch {
      return undefined;
    }
  },
  async rename(from, to) {
    await vscode.workspace.fs.rename(uriOf(from), uriOf(to), { overwrite: true });
  },
  async delete(path, options) {
    await vscode.workspace.fs.delete(uriOf(path), {
      recursive: options.recursive,
      useTrash: true,
    });
  },
};

export function toReportsetCandidate(candidate: PathReportsetCandidate): ReportsetCandidate {
  return {
    id: candidate.id,
    form: candidate.form,
    root: uriOf(candidate.rootPath),
    manifest: candidate.manifestPath ? uriOf(candidate.manifestPath) : undefined,
    sealed: candidate.sealedPath ? uriOf(candidate.sealedPath) : undefined,
    legacy: candidate.legacy,
    error: candidate.error,
    ambiguous: candidate.ambiguous
      ? {
          rpts: uriOf(candidate.ambiguous.rptsPath),
          sealed: uriOf(candidate.ambiguous.sealedPath),
        }
      : undefined,
  };
}

export function classifyReportsetUris(
  paths: vscode.Uri[],
  workspaceRoot: vscode.Uri
): ReportsetCandidate[] {
  return classifyReportsetPaths(
    paths.map((path) => path.fsPath),
    workspaceRoot.fsPath
  ).map(toReportsetCandidate);
}

/** The canonical path a reportset writes (manifest for `.rpts`, file for `.rptz`). */
export function reportsetPath(ref: ReportsetRef): vscode.Uri {
  return ref.sealed ?? ref.manifest ?? ref.root;
}

/** `true` when the reportset lives directly in the workspace root. */
export function isWorkspaceRootReportset(
  ref: ReportsetRef,
  workspaceRootUri: vscode.Uri
): boolean {
  const projectRoot =
    ref.form === "container" ? vscode.Uri.joinPath(ref.root, "..") : ref.root;
  return projectRoot.toString() === workspaceRootUri.toString();
}

/**
 * A canonical `.rpts`/`.rptz` form of `id` already exists in `parent`: an
 * import must not silently create a second form of the same reportset.
 * Returns the loud message, or undefined when the parent is free.
 */
export async function canonicalConflict(
  parent: vscode.Uri,
  id: string
): Promise<string | undefined> {
  return canonicalConflictCore(vscodeFs, parent.fsPath, id);
}

/** Loads one reportset from its canonical form (file, container or sealed). */
export async function loadReportset(ref: ReportsetRef): Promise<LoadedReportset> {
  const loaded = await loadReportsetCore(vscodeFs, pathRef(ref));
  return { ...loaded, ref: uriRef(loaded.ref) };
}

/**
 * Packs a reportset into `.rptz` bytes without writing anything. The manifest
 * is the canonical v2 text (byte-exact); companion files are the in-memory
 * asset map plus any referenced path read from `ref.root`. A referenced file
 * with no bytes fails loudly with the full list (rptz §3) — never a silently
 * incomplete container.
 */
export async function packReportsetToBytes(
  ref: ReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown,
  manifestText?: string
): Promise<Uint8Array> {
  return packReportsetCore(
    vscodeFs,
    pathRef(ref),
    ir,
    assets,
    sampleData,
    manifestText
  );
}

/**
 * Saves the canonical form of a reportset:
 * - file: the manifest (the ledger stays beside it);
 * - legacy: **promotes** to `<root>/<id>.rpts` (the legacy file is untouched);
 * - container: `<root>/<id>.rpts` + the ledger inside the folder;
 * - sealed: repacks the `.rptz` (temp file + rename) and writes the ledger
 *   beside it.
 */
export async function saveReportset(
  ref: ReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown,
  manifestText?: string
): Promise<SaveReportsetResult> {
  const saved = await saveReportsetCore(
    vscodeFs,
    pathRef(ref),
    ir,
    assets,
    sampleData,
    manifestText
  );
  return { ref: uriRef(saved.ref), written: uriOf(saved.writtenPath) };
}

/**
 * Unpacks a sealed reportset into the workspace: an entry set of exactly
 * `report.rpts` becomes the file form, anything else the container form
 * (`<id>.rpts/` with the manifest, assets and sample data). Refuses to
 * overwrite without `overwrite` (the command owns the confirmation).
 */
export async function unpackReportsetToWorkspace(
  ref: ReportsetRef,
  targetRoot: vscode.Uri,
  overwrite = false
): Promise<ReportsetRef> {
  return uriRef(
    await unpackReportsetCore(vscodeFs, pathRef(ref), targetRoot.fsPath, overwrite)
  );
}

/** Reads the container's `sample-data.json`; undefined when absent. The file
 * form carries no companion, so this is a container-only operation. */
export async function readReportsetSampleData(ref: ReportsetRef): Promise<unknown> {
  if (ref.form !== "container") {
    throw new Error(`sample-data.json lives in the container form (got ${ref.form})`);
  }
  return readSampleDataFile(vscodeFs, ref.root.fsPath);
}

/** Writes the container's `sample-data.json` (canonical pretty JSON). */
export async function writeReportsetSampleData(
  ref: ReportsetRef,
  sampleData: unknown
): Promise<vscode.Uri> {
  if (ref.form !== "container") {
    throw new Error(`sample-data.json lives in the container form (got ${ref.form})`);
  }
  await writeSampleDataFile(vscodeFs, ref.root.fsPath, sampleData);
  return vscode.Uri.joinPath(ref.root, SAMPLE_DATA_FILENAME);
}

/**
 * Promotes the file form to the container form (`<parent>/<id>.rpts/` with the
 * manifest and companions). Explicit: the caller confirms first. Staging folder
 * + rename keeps the visible window of inconsistency small.
 */
export async function promoteFileToContainer(
  ref: ReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<ReportsetRef> {
  return uriRef(
    await promoteFileToContainerCore(vscodeFs, pathRef(ref), ir, assets, sampleData)
  );
}

/** The explicit `normalizeToFiles` operation (promotes the file form). */
export async function normalizeToFiles(
  ref: ReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<Omit<NormalizeFilesResult, "ref"> & { ref: ReportsetRef }> {
  const result = await normalizeToFilesCore(
    vscodeFs,
    pathRef(ref),
    ir,
    assets,
    sampleData
  );
  return { ...result, ref: uriRef(result.ref) };
}

/** The explicit `normalizeToEmbedded` operation (external files stay on disk). */
export async function normalizeToEmbedded(
  ref: ReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<Omit<NormalizeEmbeddedResult, "ref"> & { ref: ReportsetRef }> {
  const result = await normalizeToEmbeddedCore(
    vscodeFs,
    pathRef(ref),
    ir,
    assets,
    sampleData
  );
  return { ...result, ref: uriRef(result.ref) };
}

/** The `normalizeToFiles` core (naming/dedup lives in Rust). */
export function externalizeIr(ir: ProjectIR): {
  ir: ProjectIR;
  files: Record<string, string>;
} {
  return externalizeIrCore(ir);
}

/** The `normalizeToEmbedded` core (missing/unsupported reported by Rust). */
export function embedIr(
  ir: ProjectIR,
  assets: Record<string, string>
): {
  ir: ProjectIR;
  embedded: number;
  missing: string[];
  unsupported: string[];
} {
  return embedIrCore(ir, assets);
}

/**
 * Adds an image asset (D020 / WP33): validates, dedupes by content hash and
 * writes the container companion. The file form must be promoted first; the
 * sealed form keeps the bytes in memory and repacks on save.
 */
export async function addReportsetAsset(
  ref: ReportsetRef,
  assets: Record<string, string>,
  bytes: Uint8Array,
  originalName: string
): Promise<AddedAsset> {
  return addAssetToReportsetCore(vscodeFs, pathRef(ref), assets, bytes, originalName);
}

/** Removes one image asset from the reportset map (and the container file). */
export async function removeReportsetAsset(
  ref: ReportsetRef,
  assets: Record<string, string>,
  path: string
): Promise<Record<string, string>> {
  return removeAssetFromReportsetCore(vscodeFs, pathRef(ref), assets, path);
}

/**
 * The reportsets under the build root (D020 / WP38): the core scanner plus the
 * `[build] root`/`skip` filters, mapped to the vscode candidate shape.
 */
export async function findReportsetCandidates(
  root: vscode.Uri,
  config?: BuildAllConfig
): Promise<ReportsetCandidate[]> {
  return (await findReportsets(vscodeFs, root.fsPath, config)).map(
    toReportsetCandidate
  );
}

/**
 * Writes a starter reportset (D020 / WP35): a file form without sample data,
 * a container form with `sample-data.json` otherwise. The core validates the
 * IR through the canonical writer before anything is written.
 */
export async function writeStarterReportset(
  root: vscode.Uri,
  id: string,
  ir: ProjectIR,
  sampleData?: unknown
): Promise<{ ref: ReportsetRef; manifest: vscode.Uri }> {
  const written = await writeStarterReportsetCore(
    vscodeFs,
    root.fsPath,
    id,
    ir,
    sampleData
  );
  return { ref: uriRef(written.ref), manifest: uriOf(written.manifestPath) };
}
