// Cold-start child for the PR9 performance harness.
//
// Loads the real shipped host bundle (`dist/extension.js`) with a `vscode`
// module stub and calls `activate(context)` once, timing the two phases:
// `require` (module graph evaluation) and `activate` (logger, core wasm,
// providers, command registration). Prints one JSON line; the parent runs this
// in a fresh process per sample, which is the cold-start condition.
//
// Usage: node activationChild.cjs <extensionRoot> [<scratchDir>]
"use strict";

const Module = require("node:module");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const extensionRoot = path.resolve(process.argv[2] ?? path.join(__dirname, ".."));
const scratch = path.resolve(
  process.argv[3] ?? fs.mkdtempSync(path.join(os.tmpdir(), "rpt-perf-activation-"))
);
fs.mkdirSync(scratch, { recursive: true });

const stubPath = path.join(__dirname, "vscodeActivationStub.cjs");
const originalResolve = Module._resolveFilename;
Module._resolveFilename = function resolveFilename(request, ...rest) {
  if (request === "vscode") {
    return stubPath;
  }
  return originalResolve.call(this, request, ...rest);
};

const vscode = require(stubPath);

function makeContext() {
  const storage = vscode.Uri.file(path.join(scratch, "storage"));
  const logs = vscode.Uri.file(path.join(scratch, "logs"));
  const state = new Map();
  const memento = {
    get: (key, fallback) => (state.has(key) ? state.get(key) : fallback),
    update: async (key, value) => {
      state.set(key, value);
    },
    keys: () => [...state.keys()],
    setKeysForSync: () => undefined,
  };
  return {
    subscriptions: [],
    extensionUri: vscode.Uri.file(extensionRoot),
    extension: {
      id: "fatterdev.rpt-studio",
      packageJSON: { version: "0.0.1", name: "rpt-studio" },
      extensionUri: vscode.Uri.file(extensionRoot),
      extensionPath: extensionRoot,
    },
    globalStorageUri: storage,
    storageUri: storage,
    logUri: logs,
    globalState: memento,
    workspaceState: memento,
    secrets: {
      get: async () => undefined,
      store: async () => undefined,
      delete: async () => undefined,
      onDidChange: () => ({ dispose: () => undefined }),
    },
    asAbsolutePath: (relative) => path.join(extensionRoot, relative),
    environmentVariableCollection: {
      replace: () => undefined,
      append: () => undefined,
      prepend: () => undefined,
      clear: () => undefined,
    },
    extensionMode: 3,
    storagePath: storage.fsPath,
    globalStoragePath: storage.fsPath,
    logPath: logs.fsPath,
  };
}

const t0 = performance.now();
const extension = require(path.join(extensionRoot, "dist", "extension.js"));
const t1 = performance.now();
if (typeof extension.activate !== "function") {
  throw new Error("dist/extension.js does not export activate()");
}
const context = makeContext();
extension.activate(context);
const t2 = performance.now();

// Activation proof: the command table is populated and the subscriptions were
// registered. A stub that silently broke activation would fail here instead of
// reporting a meaningless fast time.
const commands = vscode.commands.registered.size;
if (commands < 20) {
  throw new Error(`activation registered ${commands} command(s) — expected the full table`);
}
if (context.subscriptions.length < 10) {
  throw new Error(
    `activation registered ${context.subscriptions.length} subscription(s) — expected the full set`
  );
}

process.stdout.write(
  `${JSON.stringify({
    requireMs: t1 - t0,
    activateMs: t2 - t1,
    totalMs: t2 - t0,
    commands,
    subscriptions: context.subscriptions.length,
    maxRssKb: process.resourceUsage().maxRSS,
  })}\n`
);
process.exit(0);
