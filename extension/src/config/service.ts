// The host side of the project configuration (D020 / WP34): the file watcher,
// the per-URI effective-config lookup and the change event. The format and the
// walk-up rules live in `parse.ts` (pure); this module only supplies the real
// filesystem and the workspace boundary.
import * as fs from "node:fs";
import * as path from "node:path";
import * as vscode from "vscode";
import {
  CONFIG_FILE_NAME,
  ConfigIssue,
  EffectiveConfig,
  ProjectConfig,
  parseConfig,
  resolveEffectiveConfig,
} from "./parse";

export interface ProjectConfigResult {
  config?: ProjectConfig;
  issues: ConfigIssue[];
  file?: string;
}

/** A file URI (or a path with an extension) starts the walk in its folder. */
function isFilePath(pathValue: string): boolean {
  try {
    return fs.statSync(pathValue).isFile();
  } catch {
    return /\.[A-Za-z0-9]+$/.test(pathValue);
  }
}

/**
 * The nearest-wins project config service. The walk stops at the workspace
 * folder containing the resource (never above it); a changed/created/deleted
 * `rpt-studio.toml` fires `onDidChange` so the host can refresh defaults,
 * CodeLens and diagnostics.
 */
export class ProjectConfigService implements vscode.Disposable {
  private readonly emitter = new vscode.EventEmitter<vscode.Uri>();
  public readonly onDidChange = this.emitter.event;
  private readonly watcher: vscode.FileSystemWatcher;
  private readonly textCache = new Map<string, { mtimeMs: number; text: string }>();

  public constructor() {
    this.watcher = vscode.workspace.createFileSystemWatcher(`**/${CONFIG_FILE_NAME}`);
    const changed = (uri: vscode.Uri): void => {
      this.textCache.delete(uri.fsPath);
      this.emitter.fire(uri);
    };
    this.watcher.onDidChange(changed);
    this.watcher.onDidCreate(changed);
    this.watcher.onDidDelete(changed);
  }

  /** The folder a resource's walk-up starts in (container manifests resolve
   * to their folder; a sealed file to the folder containing it). */
  public startDirFor(uri: vscode.Uri): string {
    const value = uri.fsPath;
    return isFilePath(value) ? path.dirname(value) : value;
  }

  /** The workspace folder that bounds the walk (never above it). */
  public stopDirFor(uri: vscode.Uri): string {
    return vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath ?? this.startDirFor(uri);
  }

  /** The effective config for one reportset/resource URI. */
  public effectiveConfig(uri: vscode.Uri): EffectiveConfig {
    return resolveEffectiveConfig(this.startDirFor(uri), this.stopDirFor(uri), {
      exists: (candidate) => {
        try {
          return fs.existsSync(candidate);
        } catch {
          return false;
        }
      },
      read: (candidate) => this.read(candidate),
    });
  }

  /** The effective config for a folder (build-all, the "new reportset here"
   * CodeLens and the palette default). */
  public effectiveConfigForFolder(folder: vscode.Uri): EffectiveConfig {
    return resolveEffectiveConfig(folder.fsPath, this.stopDirFor(folder), {
      exists: (candidate) => {
        try {
          return fs.existsSync(candidate);
        } catch {
          return false;
        }
      },
      read: (candidate) => this.read(candidate),
    });
  }

  /** Parses one explicit file (the CodeLens/Problems surface uses it). */
  public parseFile(file: string): ProjectConfigResult {
    const text = this.read(file);
    if (text === undefined) {
      return {
        issues: [
          {
            severity: "error",
            code: "config.parse",
            message: `cannot read ${file}`,
            line: 1,
            column: 1,
          },
        ],
        file,
      };
    }
    return { ...parseConfig(text, file), file };
  }

  private read(file: string): string | undefined {
    try {
      // Stat and read the same descriptor so the cached mtime and the text
      // describe the same open file (no check-then-read race).
      const fd = fs.openSync(file, "r");
      try {
        const stat = fs.fstatSync(fd);
        const cached = this.textCache.get(file);
        if (cached && cached.mtimeMs === stat.mtimeMs) {
          return cached.text;
        }
        const text = fs.readFileSync(fd, "utf8");
        this.textCache.set(file, { mtimeMs: stat.mtimeMs, text });
        return text;
      } finally {
        fs.closeSync(fd);
      }
    } catch {
      return undefined;
    }
  }

  public dispose(): void {
    this.watcher.dispose();
    this.emitter.dispose();
    this.textCache.clear();
  }
}
