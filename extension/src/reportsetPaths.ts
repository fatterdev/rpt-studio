// Pure reportset form model (docs/formats/rpts-v2.md §2.1, rptz.md §9).
//
// This module has no `vscode` import: it classifies forward-slash paths and is
// unit-tested in `scripts/test-reportset.cjs`. `reportset.ts` maps the results
// onto `vscode.Uri` values and owns the filesystem operations.
//
// Three forms, one id:
//   orders.rpts                    file      (self-contained)
//   orders.rpts/orders.rpts        container (manifest + assets/ + sample data)
//   orders.rptz                    sealed    (one file, rptz.md)
// Legacy `<folder>/report.rpts` (and `report.rptstudio.json`) stays readable,
// never written; a canonical sibling shadows it. Two forms of the same id in
// one parent are a loud ambiguity, never a silent preference.

export type ReportsetForm = "file" | "container" | "sealed" | "legacy";

export interface PathReportsetRef {
  id: string;
  form: ReportsetForm;
  /** file/legacy: the folder containing the manifest; container: the `.rpts`
   * folder; sealed: the folder containing the `.rptz`. */
  rootPath: string;
  /** The manifest (file/legacy/container); undefined for sealed. */
  manifestPath?: string;
  /** The `.rptz` (sealed); undefined otherwise. */
  sealedPath?: string;
  /** True when the `.rpts` form is the legacy `<folder>/report.rpts` layout. */
  legacy?: boolean;
}

export interface PathReportsetCandidate extends PathReportsetRef {
  /** Loud form error (e.g. a container folder whose manifest stem differs). */
  error?: string;
  /** The same id exists as both an `.rpts` form and a sealed `.rptz`. */
  ambiguous?: { rptsPath: string; sealedPath: string };
}

/** One filesystem deletion a resolution performs (pure; the command executes). */
export interface DeletionTarget {
  path: string;
  recursive: boolean;
}

export const LEGACY_MANIFEST = "report.rpts";
export const LEGACY_RENAMED_MANIFEST = "report.rptstudio.json";
export const RPTS_EXTENSION = ".rpts";
export const RPTZ_EXTENSION = ".rptz";

/**
 * The file form is self-contained (rpts-v2 §2.1): a path-referenced
 * `image.source` requires the container form. Pure guard used by
 * `saveReportset`; returns the loud message or undefined.
 */
export function fileFormAssetError(referencedPaths: string[]): string | undefined {
  if (referencedPaths.length === 0) {
    return undefined;
  }
  return (
    `the file form is self-contained, but this reportset references external ` +
    `asset file(s): ${referencedPaths.join(", ")}. Run ` +
    `"rpt-studio.normalizeToFiles" to promote it to the container form.`
  );
}

/**
 * The manifest bytes a pack should preserve (rptz §3/§8: "the manifest is
 * never rewritten by the container"). Returns the exact loaded text only for a
 * v2 document with no live designer edits; `undefined` means "use
 * canonicalIrText(liveIr)" (a migrated legacy document must pack v2 text, and
 * a live designer IR is the source of truth).
 */
export interface LoadedManifestSelection {
  migrated: boolean;
  manifestText: string;
}

export function manifestTextForPack(
  loaded: LoadedManifestSelection | undefined,
  live: boolean
): string | undefined {
  if (live || !loaded || loaded.migrated) {
    return undefined;
  }
  return loaded.manifestText;
}

/**
 * The batch export root for one reportset (pure, tested): a sealed file gets
 * its own `<parent>/<id>/` folder so two sealed files in one parent (and a
 * root reportset) never export over each other; file/container forms keep
 * their project folder.
 */
export function batchExportRootPath(
  form: ReportsetForm,
  rootPath: string,
  id: string
): string {
  const root = normalizePath(rootPath);
  if (form === "container") {
    return parentPath(root);
  }
  if (form === "sealed") {
    return `${root}/${id}`;
  }
  return root;
}

/**
 * Legacy promotion writes `<folder>/<id>.rpts`; a folder literally named
 * `report` would target the legacy manifest itself. Pure guard; returns the
 * loud message or undefined.
 */
export function legacyPromotionError(
  sourcePath: string,
  targetPath: string
): string | undefined {
  if (normalizePath(sourcePath) !== normalizePath(targetPath)) {
    return undefined;
  }
  return (
    `the canonical file name would collide with the legacy manifest ` +
    `(${sourcePath}); rename the project folder or run ` +
    `"rpt-studio.normalizeToFiles".`
  );
}

export function normalizePath(path: string): string {
  if (path === "") {
    return "";
  }
  // Windows paths are drive-letter (`C:\…` / `C:/…`) or UNC (`\\server\share`).
  // A POSIX file name may legally contain a backslash, so only Windows-style
  // paths convert separators: the host never rewrites a POSIX name.
  const windows = /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\");
  let normalized = windows ? path.replace(/\\/g, "/") : path;
  if (normalized.startsWith("//")) {
    // Keep the UNC prefix (`//server/share`), collapse runs in the rest.
    normalized = `//${normalized.slice(2).replace(/\/{2,}/g, "/")}`;
  } else {
    normalized = normalized.replace(/\/{2,}/g, "/");
  }
  // A filesystem root keeps its spelling (`/`, `C:/`); other trailing
  // separators are noise for the comparisons this module makes.
  if (normalized === "/" || /^[A-Za-z]:\/$/.test(normalized)) {
    return normalized;
  }
  if (normalized.length > 1 && normalized.endsWith("/")) {
    normalized = normalized.slice(0, -1);
  }
  return normalized;
}

export function basename(path: string): string {
  const normalized = normalizePath(path);
  const slash = normalized.lastIndexOf("/");
  return slash >= 0 ? normalized.slice(slash + 1) : normalized;
}

export function parentPath(path: string): string {
  const normalized = normalizePath(path);
  const slash = normalized.lastIndexOf("/");
  if (slash < 0) {
    return normalized;
  }
  if (slash === 0) {
    return "/";
  }
  const parent = normalized.slice(0, slash);
  return /^[A-Za-z]:$/.test(parent) ? `${parent}/` : parent;
}

/** The folder that owns a reportset project (container roots point one level
 * up: `reports/orders.rpts` is the container, `reports/` the project folder). */
export function projectRootPath(candidate: PathReportsetRef): string {
  return candidate.form === "container"
    ? parentPath(candidate.rootPath)
    : candidate.rootPath;
}

/** `true` when the reportset lives directly in the workspace root. */
export function isWorkspaceRootCandidate(
  candidate: PathReportsetRef,
  workspaceRoot: string
): boolean {
  return projectRootPath(candidate) === normalizePath(workspaceRoot);
}

function stem(path: string, extension: string): string {
  const name = basename(path);
  return name.slice(0, name.length - extension.length);
}

function isRpts(path: string): boolean {
  return path.endsWith(RPTS_EXTENSION);
}

function isRptz(path: string): boolean {
  return path.endsWith(RPTZ_EXTENSION);
}

/**
 * Classifies reportset file paths into candidates. Paths are absolute (or at
 * least workspace-relative) forward-slash strings; `workspaceRoot` is used for
 * the workspace-root id and sorting. Pure: no filesystem access.
 */
export function classifyReportsetPaths(
  paths: string[],
  workspaceRoot: string
): PathReportsetCandidate[] {
  const workspace = normalizePath(workspaceRoot);
  const candidates: PathReportsetCandidate[] = [];
  const seen = new Set<string>();
  const canonicalParents = new Set<string>();
  const legacyByRoot = new Map<string, PathReportsetCandidate>();

  for (const raw of paths) {
    const path = normalizePath(raw);
    if (seen.has(path)) {
      continue;
    }
    seen.add(path);
    const name = basename(path);
    const parent = parentPath(path);

    if (isRptz(path)) {
      candidates.push({
        id: stem(path, RPTZ_EXTENSION),
        form: "sealed",
        rootPath: parent,
        sealedPath: path,
      });
      continue;
    }

    if (name === LEGACY_RENAMED_MANIFEST) {
      const legacy: PathReportsetCandidate = {
        id: basename(parent) || "workspace",
        form: "legacy",
        rootPath: parent,
        manifestPath: path,
        legacy: true,
      };
      const previous = legacyByRoot.get(parent);
      if (!previous || previous.manifestPath === undefined) {
        legacyByRoot.set(parent, legacy);
      }
      continue;
    }

    if (!isRpts(path)) {
      continue;
    }

    const parentName = basename(parent);
    if (parentName.endsWith(RPTS_EXTENSION)) {
      const folderStem = parentName.slice(0, parentName.length - RPTS_EXTENSION.length);
      const fileStem = stem(path, RPTS_EXTENSION);
      if (folderStem === fileStem) {
        candidates.push({
          id: fileStem,
          form: "container",
          rootPath: parent,
          manifestPath: path,
        });
        canonicalParents.add(parentPath(parent));
      } else {
        // A `.rpts` folder must carry the manifest with the same stem: a
        // mismatched name is loud, never silently treated as a plain file.
        candidates.push({
          id: folderStem,
          form: "container",
          rootPath: parent,
          manifestPath: path,
          error:
            `container folder "${parentName}" must contain the manifest ` +
            `"${folderStem}${RPTS_EXTENSION}", not "${name}"`,
        });
      }
      continue;
    }

    if (name === LEGACY_MANIFEST) {
      const legacy: PathReportsetCandidate = {
        id: basename(parent) || "workspace",
        form: "legacy",
        rootPath: parent,
        manifestPath: path,
        legacy: true,
      };
      const previous = legacyByRoot.get(parent);
      if (!previous || previous.manifestPath?.endsWith(LEGACY_RENAMED_MANIFEST)) {
        legacyByRoot.set(parent, legacy);
      }
      continue;
    }

    candidates.push({
      id: stem(path, RPTS_EXTENSION),
      form: "file",
      rootPath: parent,
      manifestPath: path,
    });
    canonicalParents.add(parent);
  }

  // Legacy files are read-only compatibility: a canonical `.rpts` file or a
  // container in the same project folder shadows them (never two ids).
  for (const legacy of legacyByRoot.values()) {
    if (!canonicalParents.has(legacy.rootPath)) {
      candidates.push(legacy);
    }
  }

  // Ambiguity: the same project folder + id as both `.rpts` and `.rptz`.
  const merged: PathReportsetCandidate[] = [];
  const sealedById = new Map<string, PathReportsetCandidate>();
  const rptsById = new Map<string, PathReportsetCandidate>();
  const errors: PathReportsetCandidate[] = [];
  for (const candidate of candidates) {
    if (candidate.error) {
      errors.push(candidate);
      continue;
    }
    // The sealed file lives beside the `.rpts` form, so a container's project
    // folder (one level up from the container root) is the identity root.
    const key = `${projectRootPath(candidate)}\u0000${candidate.id}`;
    if (candidate.form === "sealed") {
      sealedById.set(key, candidate);
    } else {
      rptsById.set(key, candidate);
    }
  }
  for (const [key, rpts] of rptsById) {
    const sealed = sealedById.get(key);
    if (sealed) {
      merged.push({
        ...rpts,
        sealedPath: sealed.sealedPath,
        ambiguous: {
          rptsPath: rpts.manifestPath ?? rpts.rootPath,
          sealedPath: sealed.sealedPath as string,
        },
      });
      sealedById.delete(key);
    } else {
      merged.push(rpts);
    }
  }
  merged.push(...sealedById.values());
  merged.push(...errors);

  merged.sort((left, right) => {
    const leftRoot = isWorkspaceRootCandidate(left, workspace) ? 0 : 1;
    const rightRoot = isWorkspaceRootCandidate(right, workspace) ? 0 : 1;
    if (leftRoot !== rightRoot) {
      return leftRoot - rightRoot;
    }
    return (
      projectRootPath(left).localeCompare(projectRootPath(right)) ||
      left.id.localeCompare(right.id)
    );
  });
  return merged;
}

/**
 * The deletion targets of an ambiguity resolution (pure): keep `.rpts` deletes
 * the sealed file; keep `.rptz` deletes the `.rpts` form (a container folder
 * recursively, a file otherwise).
 */
export function ambiguityDeletionTargets(
  candidate: PathReportsetCandidate,
  keep: "rpts" | "sealed"
): DeletionTarget[] {
  if (!candidate.ambiguous) {
    return [];
  }
  if (keep === "sealed") {
    if (candidate.form === "container") {
      return [{ path: candidate.rootPath, recursive: true }];
    }
    return [
      {
        path: candidate.manifestPath ?? candidate.ambiguous.rptsPath,
        recursive: false,
      },
    ];
  }
  return [{ path: candidate.ambiguous.sealedPath, recursive: false }];
}
