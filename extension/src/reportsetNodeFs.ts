// Node filesystem adapter for the shared reportset core (the MCP server).
// Paths are forward-slash absolute strings; Node accepts them on every
// platform. Keep this small: all reportset rules live in `reportsetCore.ts`.
import { promises as fsp } from "node:fs";
import type { ReportsetFs } from "./reportsetCore";

export function nodeReportsetFs(): ReportsetFs {
  return {
    async readFile(path) {
      return new Uint8Array(await fsp.readFile(path));
    },
    async writeFile(path, bytes) {
      await fsp.writeFile(path, bytes);
    },
    async mkdir(path) {
      await fsp.mkdir(path, { recursive: true });
    },
    async readdir(path) {
      const entries = await fsp.readdir(path, { withFileTypes: true });
      return entries.map((entry) => ({
        name: entry.name,
        directory: entry.isDirectory(),
      }));
    },
    async stat(path) {
      try {
        const stat = await fsp.stat(path);
        return { directory: stat.isDirectory() };
      } catch {
        return undefined;
      }
    },
    async rename(from, to) {
      // `fs.rename` replaces an existing target atomically on Windows
      // (`MoveFileEx`) and POSIX. The temp is always a sibling of the target,
      // so a cross-device rename cannot happen; a locked target fails loudly
      // instead of falling back to a non-atomic copy (PR11: no partial write).
      await fsp.rename(from, to);
    },
    async delete(path, options) {
      await fsp.rm(path, { recursive: options.recursive, force: true });
    },
  };
}
