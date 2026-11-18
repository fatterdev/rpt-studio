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
      try {
        await fsp.rename(from, to);
      } catch (err) {
        // Windows refuses rename-over-existing (EPERM/EEXIST). Overwrite the
        // target in place and drop the temp; the old bytes stay until the
        // copy starts, unlike a delete-then-rename window.
        const code = (err as NodeJS.ErrnoException).code;
        if (code !== "EEXIST" && code !== "EPERM") {
          throw err;
        }
        await fsp.copyFile(from, to);
        await fsp.rm(from, { force: true });
      }
    },
    async delete(path, options) {
      await fsp.rm(path, { recursive: options.recursive, force: true });
    },
  };
}
