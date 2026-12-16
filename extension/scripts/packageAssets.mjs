// Copies the repository-level license/notice files into the extension package
// root so `vsce package` ships them next to package.json. Both files are build
// inputs (the extension/ copies are gitignored); the tracked source of truth is
// the repository root.
import { copyFileSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const extensionRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  ".."
);
const repoRoot = path.resolve(extensionRoot, "..");

for (const name of ["LICENSE", "NOTICE"]) {
  const from = path.join(repoRoot, name);
  if (!existsSync(from)) {
    console.error(`missing ${name} at the repository root: ${from}`);
    process.exit(1);
  }
  copyFileSync(from, path.join(extensionRoot, name));
  console.log(`copied ${name} into the extension package root`);
}
