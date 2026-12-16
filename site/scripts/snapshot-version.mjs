// Builds one version snapshot from the current checkout.
//
// Usage (from the release tag, in site/):
//
//   npm run snapshot:version -- v1
//   npm run snapshot:version -- v1 --force   # replace an existing artifact
//
// The build runs with BASE_PATH=/v1 so every asset, link and canonical URL in
// the snapshot points under /v1/. The result is moved to
// site/.cache/versions/v1/ (gitignored) and the normal site build merges it
// into dist/v1/ once the id is declared in src/data/versions.mjs. CI must
// build the same artifact from the tag before the site build; see site/README.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";
import { spawnSync } from "node:child_process";
import { currentVersion } from "../src/data/versions.mjs";
import { siteUrl } from "../src/data/site.mjs";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const distRoot = path.join(siteRoot, "dist");
const cacheRoot = path.join(siteRoot, ".cache", "versions");

function fail(message) {
  console.error(`snapshot-version: ${message}`);
  process.exit(1);
}

const args = process.argv.slice(2);
const force = args.includes("--force");
const id = args.find((arg) => !arg.startsWith("--"));

if (!id) fail("usage: npm run snapshot:version -- <id> [--force]  (e.g. v1)");
if (!/^[a-z0-9][a-z0-9.-]*$/i.test(id)) fail(`invalid snapshot id: ${id}`);
if (id === "latest") fail('"latest" is reserved for the current-docs alias');

const target = path.join(cacheRoot, id);
if (fs.existsSync(target) && !force) {
  fail(`${path.relative(siteRoot, target)} already exists; pass --force to replace it`);
}

const buildEnv = {
  ...process.env,
  SITE_URL: process.env.SITE_URL ?? siteUrl,
  BASE_PATH: `/${id}`,
  SITE_SNAPSHOT: id,
  REQUIRE_RUNTIME: process.env.REQUIRE_RUNTIME ?? "1",
};

console.log(
  `snapshot-version: building ${id} with SITE_URL=${buildEnv.SITE_URL} BASE_PATH=${buildEnv.BASE_PATH}`
);

// `npm run` sets npm_execpath to npm-cli.js: running it with the current Node
// avoids the Windows .cmd spawn problem. A direct `node scripts/...` call
// falls back to the npm shim through the shell.
const npmCli = process.env.npm_execpath;
const npmCommand = npmCli ? process.execPath : process.platform === "win32" ? "npm.cmd" : "npm";
const npmArgs = npmCli ? [npmCli, "run", "build"] : ["run", "build"];
const result = spawnSync(npmCommand, npmArgs, {
  cwd: siteRoot,
  env: buildEnv,
  stdio: "inherit",
  shell: !npmCli && process.platform === "win32",
});

if (result.error) throw result.error;
if (result.status !== 0) fail(`the snapshot build failed with exit code ${result.status}`);
if (!fs.existsSync(path.join(distRoot, "index.html"))) {
  fail("the snapshot build produced no dist/index.html");
}

// The frozen tree is link-checked against its own base before it is stored;
// the current-site gate skips it afterwards.
console.log(`snapshot-version: checking internal links under ${buildEnv.BASE_PATH}/`);
const linkCheck = spawnSync(process.execPath, ["scripts/check-links.mjs"], {
  cwd: siteRoot,
  env: buildEnv,
  stdio: "inherit",
});
if (linkCheck.error) throw linkCheck.error;
if (linkCheck.status !== 0) {
  fail("the snapshot's internal links do not resolve under its base path");
}

if (fs.existsSync(target)) fs.rmSync(target, { recursive: true, force: true });
fs.mkdirSync(cacheRoot, { recursive: true });
fs.cpSync(distRoot, target, { recursive: true });

fs.writeFileSync(
  path.join(target, "snapshot.json"),
  `${JSON.stringify(
    {
      id,
      version: currentVersion,
      siteUrl: buildEnv.SITE_URL,
      basePath: buildEnv.BASE_PATH,
    },
    null,
    2
  )}\n`,
  "utf8"
);

// The snapshot artifact is the source of truth; a normal build rebuilds dist/.
fs.rmSync(distRoot, { recursive: true, force: true });

console.log(`snapshot-version: ${id} (${currentVersion}) -> ${path.relative(siteRoot, target)}/`);
console.log(
  `next: add { id: "${id}", version: "${currentVersion}" } to site/src/data/versions.mjs, ` +
    "then run a normal build; build:versions copies the artifact to dist/" + id + "/"
);
