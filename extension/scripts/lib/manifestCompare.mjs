// Manifest comparison for the reproducible-build gate (PR12).
//
// Two clean builds of the same commit must agree on every artifact's content
// hash. A `.vsix` is a ZIP with file mtimes, so its raw bytes may differ; the
// comparison uses `contentHash` for it and the raw `sha256` for every other
// artifact. The aggregate `contentHash` is the single value a release note can
// quote.
import crypto from "node:crypto";

/** Locale-independent ordering: the aggregate must be stable on every host. */
function compareText(left, right) {
  return left < right ? -1 : left > right ? 1 : 0;
}

/** The aggregate over sorted `path\0contentHash\n` rows (the manifest's value). */
export function aggregateContentHash(artifacts) {
  const hash = crypto.createHash("sha256");
  for (const artifact of [...artifacts].sort((a, b) => compareText(a.path, b.path))) {
    hash.update(artifact.path, "utf8");
    hash.update("\0");
    hash.update(artifact.contentHash, "utf8");
    hash.update("\n");
  }
  return hash.digest("hex");
}

export function compareManifests(left, right) {
  const mismatches = [];
  const same = (label, a, b) => {
    if (JSON.stringify(a) !== JSON.stringify(b)) {
      mismatches.push(`${label}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`);
    }
  };
  same("schemaVersion", left.schemaVersion, right.schemaVersion);
  same("project", left.project, right.project);
  same("version", left.version, right.version);
  same("commit", left.commit, right.commit);
  same("buildCommand", left.buildCommand, right.buildCommand);
  same("toolchain", left.toolchain, right.toolchain);
  same("inputs", left.inputs, right.inputs);
  same("platform", left.platform, right.platform);
  if (left.dirty !== right.dirty) {
    mismatches.push(`dirty: ${left.dirty} != ${right.dirty} (the source state differs)`);
  }

  const byPath = (manifest) =>
    new Map((manifest.artifacts ?? []).map((artifact) => [artifact.path, artifact]));
  const leftArtifacts = byPath(left);
  const rightArtifacts = byPath(right);
  const paths = [...new Set([...leftArtifacts.keys(), ...rightArtifacts.keys()])].sort(compareText);
  let containerBytesDiffer = false;
  for (const artifactPath of paths) {
    const a = leftArtifacts.get(artifactPath);
    const b = rightArtifacts.get(artifactPath);
    if (!a || !b) {
      mismatches.push(`${artifactPath}: present in only one manifest`);
      continue;
    }
    if (a.contentHash !== b.contentHash) {
      mismatches.push(`${artifactPath}: contentHash ${a.contentHash} != ${b.contentHash}`);
    }
    if (artifactPath.endsWith(".vsix")) {
      if (a.sha256 !== b.sha256) {
        containerBytesDiffer = true;
      }
      if (a.repackedSha256 !== b.repackedSha256) {
        mismatches.push(
          `${artifactPath}: repackedSha256 ${a.repackedSha256} != ${b.repackedSha256}`
        );
      }
    } else if (a.sha256 !== b.sha256) {
      mismatches.push(`${artifactPath}: sha256 ${a.sha256} != ${b.sha256}`);
    }
  }
  same("contentHash", left.contentHash, right.contentHash);
  return { ok: mismatches.length === 0, mismatches, containerBytesDiffer };
}
