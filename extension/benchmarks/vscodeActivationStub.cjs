// The `vscode` module stub for the PR9 cold-start measurement.
//
// The harness cannot boot a real VS Code workbench (that would need the editor
// binary and a GUI), so it loads the **shipped host bundle** (`dist/extension.js`)
// in a plain Node child and calls `activate(context)` against this stub. The
// stub implements exactly the API surface activation touches (verified by the
// child failing loudly on a missing member): output channel, configuration,
// status bar, tree/webview/custom-editor registrations, commands, file watcher,
// event emitters, `Uri` and an empty `workspace.fs`.
//
// The timing this produces is the documented proxy for extension cold start:
// Node module load + bundle evaluation + `activate()` (including the vendored
// core wasm load, the designer providers and the command registration). It does
// not include Electron/VS Code process startup, which is the editor's cost, not
// the extension's. docs/PERFORMANCE.md §Method states the boundary.

class Disposable {
  constructor(fn) {
    this._fn = fn;
  }
  dispose() {
    if (this._fn) {
      const fn = this._fn;
      this._fn = undefined;
      fn();
    }
  }
}

class EventEmitter {
  constructor() {
    this.listeners = new Set();
    this.event = (listener) => {
      this.listeners.add(listener);
      return new Disposable(() => this.listeners.delete(listener));
    };
  }
  fire(value) {
    for (const listener of [...this.listeners]) {
      listener(value);
    }
  }
  dispose() {
    this.listeners.clear();
  }
}

function normalizeFsPath(value) {
  return String(value).replace(/\\/g, "/").replace(/\/+$/, "") || "/";
}

class Uri {
  constructor(fsPath) {
    this.fsPath = fsPath;
    this.path = normalizeFsPath(fsPath);
    this.scheme = "file";
  }
  toString() {
    return `file:///${this.path.replace(/^\/+/, "")}`;
  }
  with(change) {
    return new Uri(change.path ?? this.fsPath);
  }
  static file(fsPath) {
    return new Uri(String(fsPath));
  }
  static parse(value) {
    const text = String(value).replace(/^file:\/\/\//, "");
    return new Uri(text);
  }
  static joinPath(uri, ...parts) {
    const base = normalizeFsPath(uri.fsPath ?? uri.path ?? "");
    const joined = parts.reduce((acc, part) => {
      const next = String(part);
      if (next.startsWith("/")) {
        return next;
      }
      return `${acc.replace(/\/+$/, "")}/${next}`;
    }, base);
    const normalized = joined.split("/").reduce((acc, part) => {
      if (part === "" || part === ".") {
        return acc;
      }
      if (part === "..") {
        acc.pop();
        return acc;
      }
      acc.push(part);
      return acc;
    }, []);
    return new Uri(normalized.join("/"));
  }
}

const noopDisposable = () => new Disposable();

const configuration = {
  get(key, fallback) {
    return fallback;
  },
  update: async () => undefined,
  inspect: () => undefined,
};

const outputChannel = {
  name: "rpt-studio",
  appendLine: () => undefined,
  append: () => undefined,
  clear: () => undefined,
  show: () => undefined,
  hide: () => undefined,
  dispose: () => undefined,
};

function createStatusBarItem() {
  return {
    text: "",
    tooltip: undefined,
    command: undefined,
    show: () => undefined,
    hide: () => undefined,
    dispose: () => undefined,
  };
}

function createTreeView() {
  return {
    selection: [],
    onDidChangeSelection: () => noopDisposable(),
    onDidChangeVisibility: () => noopDisposable(),
    reveal: async () => undefined,
    dispose: () => undefined,
  };
}

function createFileSystemWatcher() {
  return {
    onDidCreate: () => noopDisposable(),
    onDidChange: () => noopDisposable(),
    onDidDelete: () => noopDisposable(),
    dispose: () => undefined,
  };
}

const workspaceFs = {
  async readFile() {
    throw new Error("the activation stub has no filesystem");
  },
  async writeFile() {
    throw new Error("the activation stub has no filesystem");
  },
  async createDirectory() {
    throw new Error("the activation stub has no filesystem");
  },
  async readDirectory() {
    throw new Error("the activation stub has no filesystem");
  },
  async stat() {
    throw new Error("the activation stub has no filesystem");
  },
  async delete() {
    throw new Error("the activation stub has no filesystem");
  },
  async rename() {
    throw new Error("the activation stub has no filesystem");
  },
};

const commands = {
  registered: new Map(),
  registerCommand(id, handler) {
    commands.registered.set(id, handler);
    return new Disposable(() => commands.registered.delete(id));
  },
  async executeCommand(id) {
    return undefined;
  },
  async getCommands() {
    return [...commands.registered.keys()];
  },
};

const window = {
  createOutputChannel: () => outputChannel,
  createStatusBarItem,
  createTreeView,
  registerTreeDataProvider: noopDisposable,
  registerWebviewViewProvider: noopDisposable,
  registerCustomEditorProvider: noopDisposable,
  registerWebviewPanelSerializer: noopDisposable,
  onDidChangeActiveTextEditor: noopDisposable,
  onDidChangeTextEditorSelection: noopDisposable,
  onDidChangeVisibleTextEditors: noopDisposable,
  async showInformationMessage() {
    return undefined;
  },
  async showWarningMessage() {
    return undefined;
  },
  async showErrorMessage() {
    return undefined;
  },
  async showQuickPick() {
    return undefined;
  },
  async showInputBox() {
    return undefined;
  },
  async showOpenDialog() {
    return undefined;
  },
  async showSaveDialog() {
    return undefined;
  },
  async showTextDocument() {
    return undefined;
  },
  activeTextEditor: undefined,
  visibleTextEditors: [],
};

const workspace = {
  workspaceFolders: undefined,
  getConfiguration: () => configuration,
  onDidChangeConfiguration: noopDisposable,
  onDidSaveTextDocument: noopDisposable,
  onDidChangeWorkspaceFolders: noopDisposable,
  onDidOpenTextDocument: noopDisposable,
  onDidChangeTextDocument: noopDisposable,
  onDidCloseTextDocument: noopDisposable,
  createFileSystemWatcher,
  fs: workspaceFs,
  async findFiles() {
    return [];
  },
  getWorkspaceFolder: () => undefined,
  async openTextDocument() {
    return { getText: () => "", uri: Uri.file("") };
  },
  asRelativePath: (value) => String(value),
};

const languages = {
  createDiagnosticCollection: () => ({
    set: () => undefined,
    delete: () => undefined,
    clear: () => undefined,
    dispose: () => undefined,
  }),
  registerCodeLensProvider: noopDisposable,
};

module.exports = {
  version: "1.100.0-stub",
  Uri,
  Disposable,
  EventEmitter,
  MarkdownString: class MarkdownString {
    constructor(value = "") {
      this.value = value;
    }
    appendMarkdown(value) {
      this.value += value;
      return this;
    }
  },
  ThemeIcon: class ThemeIcon {
    constructor(id) {
      this.id = id;
    }
  },
  TreeItem: class TreeItem {
    constructor(label, collapsibleState) {
      this.label = label;
      this.collapsibleState = collapsibleState;
    }
  },
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  StatusBarAlignment: { Left: 1, Right: 2 },
  ConfigurationTarget: { Global: 1, Workspace: 2, WorkspaceFolder: 3 },
  ViewColumn: { Active: -1, Beside: -2, One: 1, Two: 2 },
  window,
  workspace,
  languages,
  commands,
  env: {
    language: "en",
    appName: "Visual Studio Code",
    clipboard: { writeText: async () => undefined },
    openExternal: async () => true,
  },
  lm: undefined,
};
