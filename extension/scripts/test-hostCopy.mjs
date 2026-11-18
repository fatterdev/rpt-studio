// Host copy gate (D017 / WP31 content pass): every host notification/QuickPick
// key has English + Italian, interpolation works, and English is the default.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-host-copy-"));

function load(entry, name) {
  const outfile = path.join(tmp, `${name}.cjs`);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(outfile).href);
}

const host = await load("src/hostCopy.ts", "hostCopy");
const i18n = await load("src/i18n.ts", "i18n");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const keys = Object.keys(host.HOST_COPY);
check("host copy has a substantial catalog", keys.length >= 100, `${keys.length}`);
check("every host key has both languages", i18n.catalogGaps(host.HOST_COPY).length === 0, i18n.catalogGaps(host.HOST_COPY).join(", "));
check("no empty host translations", Object.values(host.HOST_COPY).every((entry) => entry.en.trim() && entry.it.trim()));

host.setHostCopyLocale("en-US");
check("English is the default", host.tHost("openFolderFirst") === "rpt-studio: open a folder first.");
host.setHostCopyLocale("it-IT");
check("Italian host copy", host.tHost("openFolderFirst") === "rpt-studio: apri prima una cartella.");
check("interpolation works", host.tHost("errorPrefixed", { message: "boom" }) === "rpt-studio: boom");
check("unknown locale falls back to English", (host.setHostCopyLocale("de-DE"), host.tHost("openFolderFirst").startsWith("rpt-studio: open a folder")));
check("Italian is restored for the next checks", (host.setHostCopyLocale("it"), host.tHost("openFolderFirst").includes("cartella")));

console.log(failed === 0 ? "\nHOST COPY GREEN" : `\nHOST COPY: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
