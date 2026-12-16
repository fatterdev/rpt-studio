// Version snapshots and the stable /latest/ alias, merged after `astro build`.
//
// The site is latest-only until v1: `src/data/versions.mjs` has no snapshots,
// so this script only writes the /latest/ redirect and versions.json. When a
// snapshot is declared, its prebuilt artifact (built from the release tag with
// BASE_PATH=/<id>) must exist in site/.cache/versions/<id>/; it is copied to
// dist/<id>/ verbatim. A declared snapshot without an artifact, a duplicate id
// or an artifact built for another base path fails the build.
//
// Snapshots are copied after Astro and Pagefind run: the current site is what
// Pagefind indexes, and the sitemap lists the current routes only. The
// snapshot's own sitemap, robots.txt and llms.txt stay under /<id>/.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import { currentVersion, latestAlias, snapshots } from "../src/data/versions.mjs";
import { basePath, siteUrl } from "../src/data/site.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const distRoot = path.join(siteRoot, "dist");
const cacheRoot = path.join(siteRoot, ".cache", "versions");

function fail(message) {
  console.error(`build-versions: ${message}`);
  process.exit(1);
}

// `snapshot:version` runs the normal build to produce one snapshot; merging
// snapshots and writing /latest/ is the outer build's job, not the snapshot's.
if (process.env.SITE_SNAPSHOT) {
  console.log(`build-versions: skipped (building snapshot ${process.env.SITE_SNAPSHOT})`);
  process.exit(0);
}

if (!fs.existsSync(distRoot)) fail("site/dist does not exist; run `npm run build` first");

const errors = [];
const seen = new Set();

for (const snapshot of snapshots) {
  if (!snapshot || typeof snapshot.id !== "string" || !/^[a-z0-9][a-z0-9.-]*$/i.test(snapshot.id)) {
    errors.push(`snapshot id is invalid: ${JSON.stringify(snapshot?.id)}`);
    continue;
  }
  if (snapshot.id === latestAlias) {
    errors.push(`snapshot id "${latestAlias}" is reserved for the alias`);
    continue;
  }
  if (typeof snapshot.version !== "string" || !snapshot.version.trim()) {
    errors.push(`snapshot ${snapshot.id} has no version`);
  }
  if (snapshot.label !== undefined && typeof snapshot.label !== "string") {
    errors.push(`snapshot ${snapshot.id} label must be a string when present`);
  }
  if (seen.has(snapshot.id)) {
    errors.push(`duplicate snapshot id: ${snapshot.id}`);
    continue;
  }
  seen.add(snapshot.id);

  const source = path.join(cacheRoot, snapshot.id);
  const index = path.join(source, "index.html");
  if (!fs.existsSync(index)) {
    errors.push(
      `snapshot ${snapshot.id} is declared but .cache/versions/${snapshot.id}/index.html is missing; ` +
        `run \`npm run snapshot:version -- ${snapshot.id}\` from the release tag`
    );
    continue;
  }

  // A snapshot built without its base path would serve broken asset URLs at
  // /<id>/; its Astro output references "/<id>/_astro/" in the entry page.
  const html = fs.readFileSync(index, "utf8");
  if (!html.includes(`"/${snapshot.id}/`) && !html.includes(`'/${snapshot.id}/`)) {
    errors.push(
      `snapshot ${snapshot.id} was not built with BASE_PATH=/${snapshot.id}; ` +
        `rebuild it with \`npm run snapshot:version -- ${snapshot.id}\``
    );
    continue;
  }

  const destination = path.join(distRoot, snapshot.id);
  fs.rmSync(destination, { recursive: true, force: true });
  fs.cpSync(source, destination, { recursive: true });
}

if (errors.length > 0) {
  console.error(`build-versions: ${errors.length} problem(s)`);
  for (const error of errors) console.error(`  - ${error}`);
  process.exit(1);
}

const root = basePath === "/" ? "/" : `${basePath}/`;
const latestUrl = new URL(root, `${siteUrl}/`).href;

const latestHtml = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta name="robots" content="noindex" />
    <meta http-equiv="refresh" content="0; url=${root}" />
    <link rel="canonical" href="${latestUrl}" />
    <title>rpt-studio — latest</title>
  </head>
  <body>
    <p><a href="${root}">rpt-studio documentation (latest)</a></p>
  </body>
</html>
`;

fs.mkdirSync(path.join(distRoot, latestAlias), { recursive: true });
fs.writeFileSync(path.join(distRoot, latestAlias, "index.html"), latestHtml, "utf8");

const versions = {
  current: currentVersion,
  latest: latestUrl,
  snapshots: snapshots.map((snapshot) => ({
    id: snapshot.id,
    version: snapshot.version,
    label: snapshot.label ?? snapshot.id,
    url: new URL(`${root}${snapshot.id}/`, `${siteUrl}/`).href,
  })),
};
fs.writeFileSync(
  path.join(distRoot, "versions.json"),
  `${JSON.stringify(versions, null, 2)}\n`,
  "utf8"
);

const snapshotNote =
  snapshots.length === 0
    ? "latest only (no version snapshots until v1)"
    : `${snapshots.length} snapshot(s): ${snapshots.map((snapshot) => snapshot.id).join(", ")}`;
console.log(
  `build-versions: ${snapshotNote}; /${latestAlias}/ -> ${latestUrl}; versions.json (${currentVersion})`
);
