// Export result actions (D017 / WP31): the notification opens the template the
// user came for, not the README, and resolves it inside the export folder.
// Pure and vscode-free so the gate can pin the choice.
import * as path from "node:path";
import type { ExportedFile } from "./exporters/types";

export function primaryExportedFile(
  files: ExportedFile[]
): ExportedFile | undefined {
  return files.find((file) => !/^readme\.md$/i.test(file.path)) ?? files[0];
}

export function exportedFilePath(outDir: string, file: ExportedFile): string {
  return path.join(outDir, file.path);
}
