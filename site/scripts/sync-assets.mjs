// Copies the landing artwork from the repository `assets/` folder into the
// generated `site/src/assets/` folder (gitignored). Astro processes these
// through astro:assets, so the site never references a remote image or a
// committed duplicate.
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const siteRoot = path.resolve(here, "..");
const repoRoot = path.resolve(siteRoot, "..");
const sourceRoot = path.join(repoRoot, "assets");
const targetRoot = path.join(siteRoot, "src", "assets");

const files = [
  "mark.svg",
  "logo.svg",
  "banner.svg",
  "screenshots/designer.png",
  "screenshots/preview.png",
];

// Starlight always emits a favicon link; serve the mark as the site icon. It is
// generated, not committed (site/public/favicon.svg is gitignored).
const publicFiles = [{ source: "mark.svg", destination: "favicon.svg" }];

fs.rmSync(targetRoot, { recursive: true, force: true });

let copied = 0;
for (const relative of files) {
  const source = path.join(sourceRoot, relative);
  if (!fs.existsSync(source)) {
    console.error(`sync-assets: missing source asset: assets/${relative}`);
    process.exit(1);
  }
  const destination = path.join(targetRoot, relative);
  fs.mkdirSync(path.dirname(destination), { recursive: true });
  fs.copyFileSync(source, destination);
  copied += 1;
}

for (const file of publicFiles) {
  const source = path.join(sourceRoot, file.source);
  if (!fs.existsSync(source)) {
    console.error(`sync-assets: missing source asset: assets/${file.source}`);
    process.exit(1);
  }
  const destination = path.join(siteRoot, "public", file.destination);
  fs.mkdirSync(path.dirname(destination), { recursive: true });
  fs.copyFileSync(source, destination);
  copied += 1;
}

console.log(`sync-assets: ${copied} asset(s) -> src/assets/ + public/`);
