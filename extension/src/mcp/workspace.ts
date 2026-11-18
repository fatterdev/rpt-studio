// Workspace resolution for the MCP server (WP22): form transparency lives
// here, never in the tools. The caller addresses a reportset by id; this
// module scans the workspace, classifies the three canonical forms and
// returns the canonical ref — ambiguity is a loud error naming both paths.
import {
  LoadedReportset,
  ReportsetFs,
  loadReportsetCore,
  packReportsetCore,
  reportsetCorePath,
  scanReportsetPathsCore,
  sha256OfBytes,
} from "../reportsetCore";
import { PathReportsetCandidate, PathReportsetRef } from "../reportsetPaths";
import { canonicalIrText, unpackContainer } from "../coreWasm";
import { invalidParams } from "./protocol";

export interface McpContext {
  workspace: string;
  fs: ReportsetFs;
}

export const REPORT_ID_PATTERN = /^[A-Za-z0-9_-]+$/;

/** One resolved reportset: the canonical ref and its live document. */
export interface ResolvedReportset {
  ref: PathReportsetRef;
  loaded: LoadedReportset;
}

export function candidatePath(candidate: PathReportsetCandidate): string {
  return (
    candidate.ambiguous?.rptsPath ??
    candidate.manifestPath ??
    candidate.sealedPath ??
    candidate.rootPath
  );
}

/** Scans the workspace and returns the one canonical ref for `id`. */
export async function resolveReportset(
  ctx: McpContext,
  id: string
): Promise<PathReportsetRef> {
  const candidates = await scanReportsetPathsCore(ctx.fs, ctx.workspace);
  const matches = candidates.filter((candidate) => candidate.id === id);
  if (matches.length === 0) {
    const known = [...new Set(candidates.map((candidate) => candidate.id))]
      .sort()
      .slice(0, 20);
    throw invalidParams(
      `reportset "${id}" was not found under ${ctx.workspace}` +
        (known.length > 0 ? `; known ids: ${known.join(", ")}` : "")
    );
  }
  const broken = matches.find((candidate) => candidate.error);
  if (broken) {
    throw invalidParams(
      `reportset "${id}" is malformed: ${broken.error} (${candidatePath(broken)})`
    );
  }
  const ambiguous = matches.find((candidate) => candidate.ambiguous);
  if (ambiguous?.ambiguous) {
    throw invalidParams(
      `reportset "${id}" exists in two forms — ${ambiguous.ambiguous.rptsPath} and ` +
        `${ambiguous.ambiguous.sealedPath}. The MCP server never picks one silently: ` +
        `keep exactly one canonical form (delete or convert the other) and retry.`
    );
  }
  if (matches.length > 1) {
    const listed = matches
      .map((candidate) => `${candidatePath(candidate)} (${candidate.form})`)
      .join(", ");
    throw invalidParams(
      `reportset id "${id}" is ambiguous: ${matches.length} reportsets match — ${listed}. ` +
        `Report ids are unique per workspace; rename or remove the duplicates.`
    );
  }
  return matches[0];
}

/** Loads the canonical document + assets for a reportset id. */
export async function loadReportsetById(
  ctx: McpContext,
  id: string
): Promise<ResolvedReportset> {
  const ref = await resolveReportset(ctx, id);
  const loaded = await loadReportsetCore(ctx.fs, ref);
  return { ref, loaded };
}

/** The exact manifest text of a reportset without validating it (the
 * `validate_report` tool must surface the findings of a broken file). */
export async function readManifestText(
  ctx: McpContext,
  ref: PathReportsetRef
): Promise<string> {
  if (ref.form === "sealed") {
    if (!ref.sealedPath) {
      throw invalidParams(`reportset "${ref.id}" is sealed but has no .rptz path`);
    }
    const entries = unpackContainer(await ctx.fs.readFile(ref.sealedPath));
    const manifest = entries.find((entry) => entry.name === "report.rpts");
    if (!manifest) {
      throw invalidParams(`the .rptz for "${ref.id}" has no report.rpts entry`);
    }
    return Buffer.from(manifest.dataBase64, "base64").toString("utf8");
  }
  const path = ref.manifestPath ?? `${ref.rootPath}/${ref.id}.rpts`;
  return Buffer.from(await ctx.fs.readFile(path)).toString("utf8");
}

/** The canonical v2 text of a live document (the definition resource). */
export function definitionText(loaded: LoadedReportset): string {
  return canonicalIrText(loaded.ir);
}

/** The `.rptz` bytes of a reportset: the sealed file for the sealed form, a
 * pack of the exact manifest + companions otherwise. */
export async function artifactBytes(
  ctx: McpContext,
  ref: PathReportsetRef,
  loaded: LoadedReportset
): Promise<Uint8Array> {
  if (ref.form === "sealed") {
    if (!ref.sealedPath) {
      throw invalidParams(`reportset "${ref.id}" is sealed but has no .rptz path`);
    }
    return ctx.fs.readFile(ref.sealedPath);
  }
  const manifestText = loaded.migrated ? undefined : loaded.manifestText;
  return packReportsetCore(
    ctx.fs,
    ref,
    loaded.ir,
    loaded.assets,
    loaded.sampleData,
    manifestText
  );
}

export function artifactDigest(bytes: Uint8Array): string {
  return sha256OfBytes(bytes);
}

/** The canonical path of a ref (manifest for `.rpts`, file for `.rptz`). */
export function resolvedPath(ref: PathReportsetRef): string {
  return reportsetCorePath(ref);
}
