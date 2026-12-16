// The reportset form operations, shared by the extension host and the MCP
// server (docs/formats/rpts-v2.md §2.1, rptz.md §9): file (`orders.rpts`),
// container (`orders.rpts/orders.rpts` + companions), sealed (`orders.rptz`)
// and the read-only legacy layout (`<folder>/report.rpts`).
//
// This module has **no `vscode` import**: every filesystem operation goes
// through the small [`ReportsetFs`] interface over forward-slash absolute
// paths. `reportset.ts` is the vscode adapter (`vscode.workspace.fs`),
// `reportsetNodeFs.ts` the Node adapter (the MCP server).
//
// The pure path classification lives in `reportsetPaths.ts`. `.rptz`
// compression never happens here — the bytes cross the wasm facade
// (`coreWasm.ts`), the single codec implementation.
import { createHash } from "node:crypto";
import { ProjectIR, walkNodes } from "./ir";
import {
  ImageFormat,
  assetFileName,
  assetHash,
  isPdfSafeFormat,
  sha256Hex,
  validateAsset,
} from "./assets";
import {
  CoreFinding,
  canonicalIrText,
  embedImages,
  externalizeImages,
  migrateReport,
  packReportset,
  unpackContainer,
} from "./coreWasm";
import { LOSS_LEDGER_FILENAME, lossLedgerMarkdown } from "./lossLedger";
import {
  classifyReportsetPaths,
  fileFormAssetError,
  legacyPromotionError,
  normalizePath,
  parentPath,
  basename,
  PathReportsetCandidate,
  PathReportsetRef,
  ReportsetForm,
} from "./reportsetPaths";

export const SAMPLE_DATA_FILENAME = "sample-data.json";

/** The reportset filesystem boundary (forward-slash absolute paths). */
export interface ReportsetFs {
  readFile(path: string): Promise<Uint8Array>;
  writeFile(path: string, bytes: Uint8Array): Promise<void>;
  mkdir(path: string): Promise<void>;
  readdir(path: string): Promise<{ name: string; directory: boolean }[]>;
  stat(path: string): Promise<{ directory: boolean } | undefined>;
  rename(from: string, to: string): Promise<void>;
  delete(path: string, options: { recursive: boolean }): Promise<void>;
}

export interface LoadedReportset {
  ref: PathReportsetRef;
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
  ref: PathReportsetRef;
  writtenPath: string;
}

export interface NormalizeFilesResult {
  ref: PathReportsetRef;
  ir: ProjectIR;
  assets: Record<string, string>;
  /** Newly externalized `assets/*` files (base64). */
  files: Record<string, string>;
  promoted: boolean;
}

export interface NormalizeEmbeddedResult {
  ref: PathReportsetRef;
  ir: ProjectIR;
  embedded: number;
  missing: string[];
  unsupported: string[];
}

/** The sha256 hex of the decoded base64 bytes (Node crypto, shared by the
 * extension host and the MCP server). */
export function sha256OfBase64(base64: string): string {
  return createHash("sha256").update(Buffer.from(base64, "base64")).digest("hex");
}

/** The sha256 hex of raw bytes (the MCP artifact digest). */
export function sha256OfBytes(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

function joinPath(root: string, relative: string): string {
  const base = normalizePath(root);
  if (base === "/") {
    return `/${relative}`;
  }
  if (/^[A-Za-z]:\/$/.test(base)) {
    return `${base}${relative}`;
  }
  return `${base}/${relative}`;
}

// ── atomic writes (PR11: no partial write, no data loss) ─────────────────────
// Every reportset file is written beside its target and renamed into place.
// The temp name is hidden, unique per process, and never a reportset extension
// (`.<name>.tmp-<pid>-<n>`), so a leftover after a hard kill is inert: the
// scanner ignores it and no loader ever reads it.

/** The stage of an atomic write that failed. */
export type ReportsetWriteStage = "write" | "rename";

/** A typed write failure: the target path, the temp path and the stage. */
export class ReportsetWriteError extends Error {
  constructor(
    public readonly stage: ReportsetWriteStage,
    public readonly path: string,
    public readonly tempPath: string | undefined,
    cause: unknown
  ) {
    super(
      `cannot ${stage === "write" ? "write" : "replace"} ${path}` +
        `${tempPath ? ` (temp ${tempPath})` : ""}: ` +
        `${cause instanceof Error ? cause.message : String(cause)}`
    );
    this.name = "ReportsetWriteError";
    this.cause = cause;
  }
}

let tempSequence = 0;

/** The hidden sibling temp path of one atomic write (unique per process). */
export function tempPathFor(path: string): string {
  tempSequence += 1;
  return `${parentPath(path)}/.${basename(path)}.tmp-${process.pid}-${tempSequence}`;
}

/**
 * Writes `bytes` to `path` atomically: create the parent, write a hidden temp
 * sibling, then rename it over the target. A failed write or rename removes
 * the temp and throws [`ReportsetWriteError`]; the previous file is untouched.
 */
export async function writeFileAtomic(
  fs: ReportsetFs,
  path: string,
  bytes: Uint8Array
): Promise<void> {
  try {
    await fs.mkdir(parentPath(path));
  } catch (err) {
    throw new ReportsetWriteError("write", path, undefined, err);
  }
  const temp = tempPathFor(path);
  try {
    await fs.writeFile(temp, bytes);
  } catch (err) {
    await fs.delete(temp, { recursive: false }).then(
      () => undefined,
      () => undefined
    );
    throw new ReportsetWriteError("write", path, temp, err);
  }
  try {
    await fs.rename(temp, path);
  } catch (err) {
    await fs.delete(temp, { recursive: false }).then(
      () => undefined,
      () => undefined
    );
    throw new ReportsetWriteError("rename", path, temp, err);
  }
}

function base64(bytes: Uint8Array): string {
  return Buffer.from(bytes).toString("base64");
}

async function readText(fs: ReportsetFs, path: string): Promise<string> {
  const bytes = await fs.readFile(path);
  return Buffer.from(bytes).toString("utf8");
}

async function exists(fs: ReportsetFs, path: string): Promise<boolean> {
  return (await fs.stat(path)) !== undefined;
}

/** The distinct path-referenced `image.source` values of a document. */
export function referencedAssetPaths(ir: ProjectIR): string[] {
  const paths = new Set<string>();
  walkNodes(ir, (node) => {
    const source = node.image?.source;
    if (source && !source.startsWith("data:")) {
      paths.add(source);
    }
  });
  return [...paths].sort();
}

async function readAssets(
  fs: ReportsetFs,
  root: string,
  paths: string[]
): Promise<Record<string, string>> {
  const assets: Record<string, string> = {};
  for (const path of paths) {
    try {
      const bytes = await fs.readFile(joinPath(root, path));
      assets[path] = base64(bytes);
    } catch {
      // Missing referenced files are a render-time `missingAsset` degradation,
      // never a load error. Packing fails loudly instead (rptz §3).
    }
  }
  return assets;
}

/** Reads a container's `sample-data.json`; absent is `undefined`, invalid JSON
 * is loud (the data view must never silently show stale values as current). */
export async function readSampleDataFile(
  fs: ReportsetFs,
  root: string
): Promise<unknown | undefined> {
  const file = joinPath(root, SAMPLE_DATA_FILENAME);
  if (!(await exists(fs, file))) {
    return undefined;
  }
  const text = await readText(fs, file);
  try {
    return JSON.parse(text) as unknown;
  } catch (err) {
    throw new Error(
      `${SAMPLE_DATA_FILENAME} is not valid JSON: ${
        err instanceof Error ? err.message : String(err)
      }`
    );
  }
}

/** Writes a container's `sample-data.json` in the canonical pretty form. */
export async function writeSampleDataFile(
  fs: ReportsetFs,
  root: string,
  value: unknown
): Promise<void> {
  await writeText(fs, joinPath(root, SAMPLE_DATA_FILENAME), sampleDataText(value));
}

/** The canonical `sample-data.json` text (2-space indent, trailing newline). */
export function sampleDataText(value: unknown): string {
  return `${JSON.stringify(value, null, 2)}\n`;
}

function sampleDataBytes(value: unknown): Uint8Array {
  return Buffer.from(sampleDataText(value), "utf8");
}

/** Loads one reportset from its canonical form (file, container or sealed). */
export async function loadReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef
): Promise<LoadedReportset> {
  if (ref.form === "sealed") {
    if (!ref.sealedPath) {
      throw new Error(`reportset "${ref.id}" is sealed but has no .rptz path`);
    }
    const bytes = await fs.readFile(ref.sealedPath);
    const entries = unpackContainer(bytes);
    const manifestEntry = entries.find((entry) => entry.name === "report.rpts");
    if (!manifestEntry) {
      throw new Error(`the .rptz for "${ref.id}" has no report.rpts entry`);
    }
    const manifest = Buffer.from(manifestEntry.dataBase64, "base64").toString("utf8");
    const migrated = migrateReport(manifest);
    const assets: Record<string, string> = {};
    let sampleData: unknown = undefined;
    for (const entry of entries) {
      if (entry.name.startsWith("assets/")) {
        assets[entry.name] = entry.dataBase64;
      } else if (entry.name === SAMPLE_DATA_FILENAME) {
        try {
          sampleData = JSON.parse(
            Buffer.from(entry.dataBase64, "base64").toString("utf8")
          ) as unknown;
        } catch (err) {
          throw new Error(
            `the ${SAMPLE_DATA_FILENAME} entry is not valid JSON: ${
              err instanceof Error ? err.message : String(err)
            }`
          );
        }
      }
    }
    return {
      ref,
      ir: migrated.ir,
      manifestText: manifest,
      assets,
      sampleData,
      warnings: migrated.warnings,
      migrated: migrated.migrated,
    };
  }

  const manifestPath =
    ref.manifestPath ?? joinPath(ref.rootPath, `${ref.id}.rpts`);
  const text = await readText(fs, manifestPath);
  const migrated = migrateReport(text);
  // A legacy v1 file carries its images in the in-memory `assets[]` registry:
  // seed the map from the migration, then let real files beside the manifest
  // win when both exist.
  const diskAssets = await readAssets(fs, ref.rootPath, referencedAssetPaths(migrated.ir));
  return {
    ref,
    ir: migrated.ir,
    manifestText: text,
    assets: { ...migrated.assets, ...diskAssets },
    sampleData: await readSampleDataFile(fs, ref.rootPath),
    warnings: migrated.warnings,
    migrated: migrated.migrated,
  };
}

async function writeText(fs: ReportsetFs, path: string, text: string): Promise<void> {
  await writeFileAtomic(fs, path, Buffer.from(text, "utf8"));
}

async function writeSealed(
  fs: ReportsetFs,
  target: string,
  bytes: Uint8Array
): Promise<void> {
  // Atomic: write beside the target, then rename over it (rptz §9 editing
  // loop). A failure removes the temp and leaves the previous `.rptz` intact;
  // a hard kill can leave the hidden temp, which no loader or scanner reads.
  await writeFileAtomic(fs, target, bytes);
}

async function writeCompanions(
  fs: ReportsetFs,
  root: string,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<void> {
  for (const [path, encoded] of Object.entries(assets)) {
    const file = joinPath(root, path);
    await writeFileAtomic(fs, file, Buffer.from(encoded, "base64"));
  }
  if (sampleData !== undefined) {
    await writeText(fs, joinPath(root, SAMPLE_DATA_FILENAME), sampleDataText(sampleData));
  }
}

/** Writes the generated `loss-ledger.md` beside the manifest (never packed). */
export async function writeLossLedgerCore(
  fs: ReportsetFs,
  dirPath: string,
  ir: ProjectIR
): Promise<void> {
  await fs.mkdir(dirPath);
  await writeFileAtomic(
    fs,
    joinPath(dirPath, LOSS_LEDGER_FILENAME),
    Buffer.from(lossLedgerMarkdown(ir, sha256OfBase64), "utf8")
  );
}

/**
 * Packs a reportset into `.rptz` bytes without writing anything. The manifest
 * is the exact text when provided (rptz §3/§8: the container never rewrites
 * it), otherwise the canonical v2 text. Companion files are the in-memory
 * asset map plus any referenced path read from `ref.rootPath`. A referenced
 * file with no bytes fails loudly with the full list (rptz §3) — never a
 * silently incomplete container.
 */
export async function packReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown,
  manifestText?: string
): Promise<Uint8Array> {
  const manifest = manifestText ?? canonicalIrText(ir);
  const files: Record<string, string> = {};
  const missing: string[] = [];
  for (const path of referencedAssetPaths(ir)) {
    if (Object.prototype.hasOwnProperty.call(assets, path)) {
      files[path] = assets[path];
      continue;
    }
    try {
      files[path] = base64(await fs.readFile(joinPath(ref.rootPath, path)));
    } catch {
      missing.push(path);
    }
  }
  if (missing.length > 0) {
    throw new Error(
      `the reportset references ${missing.length} missing asset file(s): ${missing.join(", ")}`
    );
  }
  if (sampleData !== undefined) {
    files[SAMPLE_DATA_FILENAME] = base64(sampleDataBytes(sampleData));
  } else if (ref.form === "container") {
    // The container owns the companion; a stray sample-data.json beside a
    // file/sealed form is not part of the reportset.
    const diskSample = joinPath(ref.rootPath, SAMPLE_DATA_FILENAME);
    if (await exists(fs, diskSample)) {
      files[SAMPLE_DATA_FILENAME] = base64(await fs.readFile(diskSample));
    }
  }
  return packReportset(manifest, JSON.stringify(files));
}

/**
 * Saves the canonical form of a reportset:
 * - file: the manifest (the ledger stays beside it);
 * - legacy: **promotes** to `<root>/<id>.rpts` (the legacy file is untouched);
 * - container: `<root>/<id>.rpts` + the ledger inside the folder;
 * - sealed: repacks the `.rptz` (temp file + rename) and writes the ledger
 *   beside it.
 *
 * `manifestText` is the exact text to write when the caller already produced
 * the canonical form (the MCP editing loop); otherwise the live IR is
 * serialized through the canonical writer.
 */
export async function saveReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown,
  manifestText?: string
): Promise<SaveReportsetResult> {
  const text = manifestText ?? canonicalIrText(ir);

  if (ref.form === "file" || ref.form === "legacy") {
    // The file form carries zero external companions (rpts-v2 §2.1). A legacy
    // document's migrated asset bytes are not silently dropped: the explicit
    // Normalize to Files promotion is what materializes them.
    const assetError = fileFormAssetError(referencedAssetPaths(ir));
    if (assetError) {
      throw new Error(assetError);
    }
  }

  if (ref.form === "sealed") {
    if (!ref.sealedPath) {
      throw new Error(`reportset "${ref.id}" is sealed but has no .rptz path`);
    }
    const bytes = await packReportsetCore(
      fs,
      ref,
      ir,
      assets,
      sampleData,
      text
    );
    await writeSealed(fs, ref.sealedPath, bytes);
    await writeLossLedgerCore(fs, ref.rootPath, ir);
    return { ref, writtenPath: ref.sealedPath };
  }

  if (ref.form === "legacy") {
    const target = joinPath(ref.rootPath, `${ref.id}.rpts`);
    const source = ref.manifestPath;
    if (!source) {
      throw new Error(`legacy reportset "${ref.id}" has no manifest path`);
    }
    if (normalizePath(source) === normalizePath(target)) {
      throw new Error(legacyPromotionError(source, target) as string);
    }
    if (await exists(fs, target)) {
      throw new Error(
        `${target} already exists; refusing to overwrite the canonical form of "${ref.id}"`
      );
    }
    await writeText(fs, target, text);
    await writeLossLedgerCore(fs, ref.rootPath, ir);
    return {
      ref: { id: ref.id, form: "file", rootPath: ref.rootPath, manifestPath: target },
      writtenPath: target,
    };
  }

  const manifest =
    ref.manifestPath ?? joinPath(ref.rootPath, `${ref.id}.rpts`);
  if (ref.form === "container") {
    // Folder form: companions first, manifest last (a partial write never
    // points at missing assets/sample data).
    await writeCompanions(fs, ref.rootPath, assets, sampleData);
  }
  await writeText(fs, manifest, text);
  await writeLossLedgerCore(fs, ref.rootPath, ir);
  return { ref, writtenPath: manifest };
}

/**
 * Unpacks a sealed reportset into the workspace: an entry set of exactly
 * `report.rpts` becomes the file form, anything else the container form
 * (`<id>.rpts/` with the manifest, assets and sample data). Refuses to
 * overwrite without `overwrite` (the command owns the confirmation).
 */
export async function unpackReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  targetRoot: string,
  overwrite = false
): Promise<PathReportsetRef> {
  if (ref.form !== "sealed" || !ref.sealedPath) {
    throw new Error(`reportset "${ref.id}" is not sealed`);
  }
  const bytes = await fs.readFile(ref.sealedPath);
  const entries = unpackContainer(bytes);
  const manifestEntry = entries.find((entry) => entry.name === "report.rpts");
  if (!manifestEntry) {
    throw new Error(`the .rptz for "${ref.id}" has no report.rpts entry`);
  }
  const manifestText = Buffer.from(manifestEntry.dataBase64, "base64").toString("utf8");
  const companions = entries.filter((entry) => entry.name !== "report.rpts");

  if (companions.length === 0) {
    const target = joinPath(targetRoot, `${ref.id}.rpts`);
    if ((await exists(fs, target)) && !overwrite) {
      throw new Error(`${target} already exists`);
    }
    // Atomic replace: no delete-then-write window; a failure leaves the
    // previous file untouched.
    await writeText(fs, target, manifestText);
    return { id: ref.id, form: "file", rootPath: targetRoot, manifestPath: target };
  }

  const folder = joinPath(targetRoot, `${ref.id}.rpts`);
  const present = await exists(fs, folder);
  if (present && !overwrite) {
    throw new Error(`${folder} already exists`);
  }
  // Build the complete reportset in a hidden staging folder, then swap it in
  // (old folder → backup, staging → target). A failure restores the backup;
  // a hard kill can leave the backup, which holds the previous reportset.
  const staging = joinPath(
    targetRoot,
    `.${ref.id}.rpts.unpack-${process.pid}-${(tempSequence += 1)}`
  );
  const backup = joinPath(
    targetRoot,
    `.${ref.id}.rpts.backup-${process.pid}-${(tempSequence += 1)}`
  );
  let movedOld = false;
  try {
    await fs.mkdir(staging);
    const manifest = joinPath(staging, `${ref.id}.rpts`);
    await writeText(fs, manifest, manifestText);
    for (const entry of companions) {
      const file = joinPath(staging, entry.name);
      await writeFileAtomic(fs, file, Buffer.from(entry.dataBase64, "base64"));
    }
    if (present) {
      await fs.rename(folder, backup);
      movedOld = true;
    }
    await fs.rename(staging, folder);
  } catch (err) {
    await fs.delete(staging, { recursive: true }).then(
      () => undefined,
      () => undefined
    );
    if (movedOld) {
      try {
        if (!(await exists(fs, folder))) {
          await fs.rename(backup, folder);
        }
      } catch {
        // The backup stays on disk; the error below is the loud failure.
      }
    }
    throw err;
  }
  if (movedOld) {
    await fs.delete(backup, { recursive: true }).then(
      () => undefined,
      () => undefined
    );
  }
  return {
    id: ref.id,
    form: "container",
    rootPath: folder,
    manifestPath: joinPath(folder, `${ref.id}.rpts`),
  };
}

/**
 * Promotes the file form to the container form (`<parent>/<id>.rpts/` with the
 * manifest and companions). Explicit: the caller confirms first. Staging folder
 * + rename keeps the visible window of inconsistency small.
 */
export async function promoteFileToContainerCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<PathReportsetRef> {
  if (ref.form !== "file" && ref.form !== "legacy") {
    throw new Error(`only the file form can be promoted (got ${ref.form})`);
  }
  if (!ref.manifestPath) {
    throw new Error(`reportset "${ref.id}" has no manifest path`);
  }
  const target = joinPath(ref.rootPath, `${ref.id}.rpts`);
  const samePath = normalizePath(ref.manifestPath) === normalizePath(target);
  // The file form's manifest is exactly `<id>.rpts`: promotion replaces it
  // with the folder of the same name. A legacy manifest that happens to share
  // the target path (folder named `report`) is the case we refuse.
  if (ref.form === "legacy" && samePath) {
    throw new Error(legacyPromotionError(ref.manifestPath, target) as string);
  }
  if (!samePath && (await exists(fs, target))) {
    throw new Error(`${target} already exists`);
  }
  const staging = `${normalizePath(ref.rootPath)}/.${ref.id}.rpts.promote-${Date.now()}`;
  const backup = `${normalizePath(ref.rootPath)}/.${ref.id}.rpts.backup-${Date.now()}`;
  let movedSource = false;
  try {
    await fs.mkdir(staging);
    await fs.writeFile(
      joinPath(staging, `${ref.id}.rpts`),
      Buffer.from(canonicalIrText(ir), "utf8")
    );
    await writeCompanions(fs, staging, assets, sampleData);
    if (ref.form === "file") {
      // Move the file aside first: the path is reused by the folder. A failed
      // rename restores the source instead of deleting the reportset.
      await fs.rename(ref.manifestPath, backup);
      movedSource = true;
    }
    await fs.rename(staging, target);
  } catch (err) {
    await fs.delete(staging, { recursive: true }).then(
      () => undefined,
      () => undefined
    );
    if (movedSource) {
      try {
        if (!(await exists(fs, target))) {
          await fs.rename(backup, ref.manifestPath);
        }
      } catch {
        // The backup stays on disk; the error below is the loud failure.
      }
    }
    throw err;
  }
  if (movedSource) {
    try {
      await fs.delete(backup, { recursive: false });
    } catch {
      // A leftover backup is harmless; the promoted container is complete.
    }
  }
  await writeLossLedgerCore(fs, target, ir);
  return {
    id: ref.id,
    form: "container",
    rootPath: target,
    manifestPath: joinPath(target, `${ref.id}.rpts`),
  };
}

/** The `normalizeToFiles` core (naming/dedup lives in Rust). */
export function externalizeIrCore(ir: ProjectIR): {
  ir: ProjectIR;
  files: Record<string, string>;
} {
  return externalizeImages(JSON.stringify(ir));
}

/** The `normalizeToEmbedded` core (missing/unsupported reported by Rust). */
export function embedIrCore(
  ir: ProjectIR,
  assets: Record<string, string>
): {
  ir: ProjectIR;
  embedded: number;
  missing: string[];
  unsupported: string[];
} {
  return embedImages(JSON.stringify(ir), JSON.stringify(assets));
}

/**
 * The explicit `normalizeToFiles` operation: embedded `data:` images become
 * `assets/` files; the file form is promoted to the container form first
 * (rpts-v2 §2.1: the file form carries zero external companions).
 */
export async function normalizeToFilesCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<NormalizeFilesResult> {
  const result = externalizeIrCore(ir);
  const merged = { ...assets, ...result.files };
  if (ref.form === "file" || ref.form === "legacy") {
    const promoted = await promoteFileToContainerCore(
      fs,
      ref,
      result.ir,
      merged,
      sampleData
    );
    return {
      ref: promoted,
      ir: result.ir,
      assets: merged,
      files: result.files,
      promoted: true,
    };
  }
  if (ref.form === "container") {
    for (const [relative, encoded] of Object.entries(result.files)) {
      const file = joinPath(ref.rootPath, relative);
      await fs.mkdir(parentPath(file));
      await fs.writeFile(file, Buffer.from(encoded, "base64"));
    }
  }
  const saved = await saveReportsetCore(fs, ref, result.ir, merged, sampleData);
  return {
    ref: saved.ref,
    ir: result.ir,
    assets: merged,
    files: result.files,
    promoted: false,
  };
}

/** The explicit `normalizeToEmbedded` operation (external files stay on disk). */
export async function normalizeToEmbeddedCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  ir: ProjectIR,
  assets: Record<string, string>,
  sampleData?: unknown
): Promise<NormalizeEmbeddedResult> {
  const result = embedIrCore(ir, assets);
  const saved = await saveReportsetCore(fs, ref, result.ir, assets, sampleData);
  return {
    ref: saved.ref,
    ir: result.ir,
    embedded: result.embedded,
    missing: result.missing,
    unsupported: result.unsupported,
  };
}

/** One asset added to a reportset (D020 / WP33). */
export interface AddedAsset {
  /** The reportset-relative POSIX path (`assets/logo-1a2b3c4d.png`). */
  path: string;
  /** The updated asset map (path → base64). */
  assets: Record<string, string>;
  /** `false` when an identical payload already existed (dedupe by hash). */
  created: boolean;
  format: ImageFormat;
  pdfSafe: boolean;
}

/**
 * Adds an image to a reportset (D020 / WP33): validates the bytes, dedupes by
 * content hash and writes the file for the container form. The file/legacy
 * forms carry no external companions — the caller promotes first (explicit
 * prompt); the sealed form keeps the bytes in memory and repacks on save.
 */
export async function addAssetToReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  assets: Record<string, string>,
  bytes: Uint8Array,
  originalName: string
): Promise<AddedAsset> {
  const sniffed = validateAsset(originalName, bytes);
  const hash = sha256Hex(bytes);
  for (const [path, encoded] of Object.entries(assets)) {
    if (assetHash(encoded) === hash) {
      return {
        path,
        assets,
        created: false,
        format: sniffed.format,
        pdfSafe: isPdfSafeFormat(sniffed.format),
      };
    }
  }
  if (ref.form === "file" || ref.form === "legacy") {
    throw new Error(
      `the file form carries no external assets; promote "${ref.id}" to the container form first`
    );
  }
  const path = assetFileName(originalName, bytes);
  if (ref.form === "container") {
    await writeFileAtomic(fs, joinPath(ref.rootPath, path), bytes);
  }
  return {
    path,
    assets: { ...assets, [path]: base64(bytes) },
    created: true,
    format: sniffed.format,
    pdfSafe: isPdfSafeFormat(sniffed.format),
  };
}

/**
 * Removes one asset from a reportset (D020 / WP33): the map entry and, for the
 * container form, the file. The caller owns the confirmation and the
 * referenced-by warning; a still-referenced source becomes `asset.missing`
 * (a typed problem), never a silent dangling path.
 */
export async function removeAssetFromReportsetCore(
  fs: ReportsetFs,
  ref: PathReportsetRef,
  assets: Record<string, string>,
  path: string
): Promise<Record<string, string>> {
  const next = { ...assets };
  delete next[path];
  if (ref.form === "container") {
    await fs.delete(joinPath(ref.rootPath, path), { recursive: false }).catch(
      () => undefined
    );
  }
  return next;
}

const IGNORE_DIRS = new Set([
  "node_modules",
  "target",
  "vendor",
  "dist",
  "export",
  ".git",
]);

/**
 * Recursive workspace scan (the MCP form-transparency resolver and the
 * extension's equivalent): walks `rootPath`, skips the build/output/ignore
 * directories and classifies the reportset paths it finds.
 */
export async function scanReportsetPathsCore(
  fs: ReportsetFs,
  rootPath: string
): Promise<PathReportsetCandidate[]> {
  const paths: string[] = [];
  const visited = new Set<string>();
  const walk = async (dir: string): Promise<void> => {
    const normalized = normalizePath(dir);
    if (visited.has(normalized)) {
      return;
    }
    visited.add(normalized);
    let entries: { name: string; directory: boolean }[];
    try {
      entries = await fs.readdir(normalized);
    } catch {
      return;
    }
    for (const entry of entries) {
      const path = `${normalized}/${entry.name}`;
      if (entry.directory) {
        // Hidden directories are atomic-write staging/backup leftovers
        // (`.orders.rpts.promote-…`, `.orders.rpts.backup-…`), never a
        // reportset root: a leftover after a crash must not appear as a
        // phantom reportset.
        if (IGNORE_DIRS.has(entry.name) || entry.name.startsWith(".")) {
          continue;
        }
        await walk(path);
      } else if (
        entry.name.endsWith(".rpts") ||
        entry.name.endsWith(".rptz") ||
        entry.name.endsWith(".rptstudio.json")
      ) {
        paths.push(path);
      }
    }
  };
  await walk(rootPath);
  return classifyReportsetPaths(paths, rootPath);
}

/**
 * A canonical `.rpts`/`.rptz` form of `id` already exists in `parent`: an
 * import must not silently create a second form of the same reportset.
 * Returns the loud message, or undefined when the parent is free.
 */
export async function canonicalConflictCore(
  fs: ReportsetFs,
  parentPathValue: string,
  id: string
): Promise<string | undefined> {
  const sealed = joinPath(parentPathValue, `${id}.rptz`);
  if (await exists(fs, sealed)) {
    return (
      `rpt-studio: "${id}" already exists as the sealed form at ${sealed}; ` +
      `run "rpt-studio.resolveReportsetAmbiguity" or choose another name.`
    );
  }
  const rpts = joinPath(parentPathValue, `${id}.rpts`);
  const stat = await fs.stat(rpts);
  if (stat?.directory) {
    return (
      `rpt-studio: "${id}" already exists as the container form at ${rpts}; ` +
      `run "rpt-studio.resolveReportsetAmbiguity" or choose another name.`
    );
  }
  return undefined;
}

/** The canonical path a reportset writes (manifest for `.rpts`, file for
 * `.rptz`). */
export function reportsetCorePath(ref: PathReportsetRef): string {
  return ref.sealedPath ?? ref.manifestPath ?? ref.rootPath;
}

export type { PathReportsetCandidate, PathReportsetRef, ReportsetForm };
