// Worker-thread isolation for batch imports (W3 hardening).
//
// The vendored `rpt-import` wasm is synchronous: calling it on the extension
// host blocks progress painting and cancellation delivery for the whole
// import of one file. Batch import/convert run each file in a dedicated
// `node:worker_threads` worker (loading the same vendored wasm from
// `<extension>/vendor/rpt-import`) and enforce a per-file timeout by
// terminating the worker. The worker is reusable across files and is killed
// on timeout/cancel/finish.
//
// No `vscode` import: the module is bundled into the extension and also
// exercised directly by plain-node tests.
import { Worker } from "node:worker_threads";
import * as fs from "node:fs";
import * as path from "node:path";

export const DEFAULT_BATCH_TIMEOUT_MS = 30000;
export const BATCH_TIMEOUT_ENV = "RPT_STUDIO_BATCH_TIMEOUT_MS";
export const BATCH_WORKER_ENV = "RPT_STUDIO_BATCH_WORKER";

/** Importer ids backed by the vendored import wasm and their wasm entry points. */
export const WORKER_IMPORTER_PROBES: Readonly<Record<string, string>> = {
  crystal: "probe",
  rdl: "probe_rdl",
  jrxml: "probe_jrxml",
  birt: "probe_birt",
  frx: "probe_frx",
  mrt: "probe_mrt",
  repx: "probe_repx",
};

export const WORKER_IMPORTER_FUNCTIONS: Readonly<Record<string, string>> = {
  crystal: "import_report",
  rdl: "import_rdl",
  jrxml: "import_jrxml",
  birt: "import_birt",
  frx: "import_frx",
  mrt: "import_mrt",
  repx: "import_repx",
};

export function isWorkerImporterId(id: string): boolean {
  return Object.prototype.hasOwnProperty.call(WORKER_IMPORTER_FUNCTIONS, id);
}

export type BatchWorkerResultKind = "not-report" | "not-found" | "error" | "init-error";

export interface BatchWorkerResultMessage {
  type: "result";
  id: number;
  ok: boolean;
  importerId?: string;
  resultJson?: string;
  kind?: BatchWorkerResultKind;
  error?: string;
  probe?: unknown;
}

export class BatchWorkerUnavailableError extends Error {
  constructor(message = "batch import worker unavailable") {
    super(message);
    this.name = "BatchWorkerUnavailableError";
  }
}

export class BatchWorkerTimeoutError extends Error {
  public readonly timeoutMs: number;
  constructor(timeoutMs: number) {
    super(`import timed out after ${timeoutMs} ms (rpt-studio.batchTimeoutMs)`);
    this.name = "BatchWorkerTimeoutError";
    this.timeoutMs = timeoutMs;
  }
}

export class BatchWorkerAbortedError extends Error {
  constructor(message = "batch import cancelled") {
    super(message);
    this.name = "BatchWorkerAbortedError";
  }
}

function parsePositiveTimeout(value: unknown): number | undefined {
  let numeric: number;
  if (typeof value === "number") {
    numeric = value;
  } else if (typeof value === "string" && value.trim() !== "") {
    numeric = Number(value.trim());
  } else {
    return undefined;
  }
  if (!Number.isFinite(numeric) || numeric <= 0) {
    return undefined;
  }
  return Math.max(1, Math.floor(numeric));
}

/**
 * Resolves the per-file timeout: env override first (useful for tests and
 * headless runs), then the `rpt-studio.batchTimeoutMs` setting when present,
 * then the 30000 ms default. Invalid values fall back instead of disabling
 * the timeout.
 */
export function resolveBatchTimeoutMs(
  configured?: unknown,
  env: NodeJS.ProcessEnv = process.env
): number {
  const fromEnv = parsePositiveTimeout(env[BATCH_TIMEOUT_ENV]);
  if (fromEnv !== undefined) {
    return fromEnv;
  }
  const fromConfig = parsePositiveTimeout(configured);
  if (fromConfig !== undefined) {
    return fromConfig;
  }
  return DEFAULT_BATCH_TIMEOUT_MS;
}

/**
 * The worker path is usable when `worker_threads` exists, the caller has not
 * opted out, and the vendored import wasm is present at the packaging path.
 * Anything else falls back to the in-process importer.
 */
/**
 * Node inherits the parent's CLI flags into worker threads by default. In a
 * VS Code Extension Development Host launched with `--inspect-brk` (F5 debug),
 * an inherited inspector flag pauses the worker at startup waiting for a
 * debugger that never attaches, so every import hits the per-file timeout.
 * Strip inspector/debug flags from the worker's execArgv.
 */
export function workerExecArgv(execArgv: readonly string[] = process.execArgv): string[] {
  return execArgv.filter(
    (arg) =>
      !/^--inspect(-brk)?(=|$)/.test(arg) &&
      !/^--inspect-port(=|$)/.test(arg) &&
      !/^--debug(-brk)?(=|$)/.test(arg)
  );
}

export function isBatchWorkerSupported(
  extensionPath: string,
  env: NodeJS.ProcessEnv = process.env
): boolean {
  const flag = env[BATCH_WORKER_ENV];
  if (flag !== undefined && /^(0|false|off|disabled)$/i.test(flag.trim())) {
    return false;
  }
  if (typeof Worker !== "function") {
    return false;
  }
  try {
    return fs.existsSync(path.join(extensionPath, "vendor", "rpt-import", "package.json"));
  } catch {
    return false;
  }
}

// The worker is evaluated from a string so it does not need its own esbuild
// entry point (the extension packaging builds only dist/extension.js). It
// loads the vendored wasm through the same package.json require path as the
// extension host's importer facade.
const WORKER_SCRIPT = `
"use strict";
const { parentPort, workerData } = require("node:worker_threads");
const path = require("node:path");
const { createRequire } = require("node:module");

const PROBES = (workerData && workerData.probes) || {};
const IMPORTS = (workerData && workerData.imports) || {};

function errorText(err) {
  return err && err.message ? String(err.message) : String(err);
}

let wasm;
try {
  const baseDir = workerData && workerData.extensionPath;
  if (!baseDir) {
    throw new Error("missing extension path for the batch import worker");
  }
  wasm = createRequire(path.join(baseDir, "vendor", "rpt-import", "package.json"))(".");
  parentPort.postMessage({ type: "ready" });
} catch (err) {
  parentPort.postMessage({ type: "init-error", error: errorText(err) });
}

parentPort.on("message", (msg) => {
  if (!msg || msg.type !== "import") {
    return;
  }
  try {
    if (!wasm) {
      parentPort.postMessage({
        type: "result",
        id: msg.id,
        ok: false,
        kind: "init-error",
        error: "the import wasm is not loaded in the batch worker",
      });
      return;
    }
    const ids = Array.isArray(msg.importerIds) && msg.importerIds.length
      ? msg.importerIds
      : (msg.importerId ? [msg.importerId] : []);
    let chosen;
    let lastId;
    let lastProbe;
    for (const id of ids) {
      const probeName = PROBES[id];
      if (!probeName || typeof wasm[probeName] !== "function") {
        continue;
      }
      lastId = id;
      const probe = JSON.parse(wasm[probeName](msg.bytes));
      lastProbe = probe;
      if (probe && probe.isReport) {
        chosen = id;
        break;
      }
      if (msg.importerId) {
        break;
      }
    }
    if (!chosen) {
      parentPort.postMessage({
        type: "result",
        id: msg.id,
        ok: false,
        kind: msg.importerId ? "not-report" : (ids.length === 1 ? "not-report" : "not-found"),
        importerId: lastId,
        probe: lastProbe,
      });
      return;
    }
    if (msg.probeOnly) {
      parentPort.postMessage({
        type: "result",
        id: msg.id,
        ok: true,
        importerId: chosen,
        probe: lastProbe,
      });
      return;
    }
    const importName = IMPORTS[chosen];
    if (!importName || typeof wasm[importName] !== "function") {
      parentPort.postMessage({
        type: "result",
        id: msg.id,
        ok: false,
        kind: "error",
        importerId: chosen,
        error: "no import function for importer " + chosen,
      });
      return;
    }
    const resultJson = wasm[importName](msg.bytes, msg.sourceName);
    parentPort.postMessage({
      type: "result",
      id: msg.id,
      ok: true,
      importerId: chosen,
      resultJson,
    });
  } catch (err) {
    parentPort.postMessage({
      type: "result",
      id: msg.id,
      ok: false,
      kind: "error",
      importerId: msg.importerId,
      error: errorText(err),
    });
  }
});
`;

export interface BatchImportWorkerOptions {
  extensionPath: string;
  /** Test hook: replace the bundled inline worker script. */
  workerScript?: string;
  /** Test hook: replace the default `workerData`. */
  workerData?: unknown;
}

export interface BatchWorkerImportRequest {
  importerId: string;
  bytes: Uint8Array;
  sourceName: string;
  timeoutMs: number;
}

export interface BatchWorkerProbeRequest {
  importerIds: string[];
  bytes: Uint8Array;
  timeoutMs: number;
}

interface WorkerJob {
  id: number;
  payload: Record<string, unknown>;
  settled: boolean;
  sent: boolean;
  timer?: ReturnType<typeof setTimeout>;
  resolve: (message: BatchWorkerResultMessage) => void;
  reject: (error: Error) => void;
}

/**
 * Owns one reusable worker thread for a batch run. Each request has its own
 * timeout: on expiry the worker is terminated and the next request lazily
 * starts a fresh one. `abortPending`/`dispose` terminate immediately.
 */
export class BatchImportWorker {
  private readonly options: BatchImportWorkerOptions;
  private worker: Worker | undefined;
  private ready = false;
  private job: WorkerJob | undefined;
  private nextId = 1;
  private disposed = false;

  constructor(options: BatchImportWorkerOptions) {
    this.options = options;
  }

  public importFile(request: BatchWorkerImportRequest): Promise<BatchWorkerResultMessage> {
    return this.request({
      type: "import",
      importerId: request.importerId,
      bytes: request.bytes,
      sourceName: request.sourceName,
    }, request.timeoutMs);
  }

  public probeImporters(request: BatchWorkerProbeRequest): Promise<BatchWorkerResultMessage> {
    return this.request({
      type: "import",
      importerIds: request.importerIds,
      probeOnly: true,
      bytes: request.bytes,
      sourceName: "",
    }, request.timeoutMs);
  }

  /** Rejects the active request (if any) and kills the worker thread. */
  public abortPending(reason: Error = new BatchWorkerAbortedError()): void {
    const job = this.job;
    if (job) {
      this.settle(job, () => job.reject(reason));
    }
    this.killWorker();
  }

  /** Permanently stops this client and terminates any worker thread. */
  public dispose(): void {
    if (this.disposed) {
      return;
    }
    this.disposed = true;
    this.abortPending(new BatchWorkerUnavailableError("batch import worker disposed"));
  }

  private request(
    payload: Record<string, unknown>,
    timeoutMs: number
  ): Promise<BatchWorkerResultMessage> {
    if (this.disposed) {
      return Promise.reject(new BatchWorkerUnavailableError("batch import worker disposed"));
    }
    if (this.job) {
      return Promise.reject(new Error("batch import worker already has an active request"));
    }
    return new Promise<BatchWorkerResultMessage>((resolve, reject) => {
      const job: WorkerJob = {
        id: this.nextId++,
        payload,
        settled: false,
        sent: false,
        resolve,
        reject,
      };
      job.timer = setTimeout(() => {
        if (job.settled) {
          return;
        }
        this.settle(job, () => job.reject(new BatchWorkerTimeoutError(timeoutMs)));
        this.killWorker();
      }, timeoutMs);
      this.job = job;
      try {
        if (!this.worker) {
          this.spawnWorker();
        }
        if (this.ready) {
          this.sendJob(job);
        }
      } catch (err) {
        this.settle(job, () =>
          job.reject(
            new BatchWorkerUnavailableError(
              `cannot start batch import worker: ${err instanceof Error ? err.message : String(err)}`
            )
          )
        );
        this.killWorker();
      }
    });
  }

  private spawnWorker(): void {
    const script = this.options.workerScript ?? WORKER_SCRIPT;
    const workerData =
      this.options.workerData ?? {
        extensionPath: this.options.extensionPath,
        probes: WORKER_IMPORTER_PROBES,
        imports: WORKER_IMPORTER_FUNCTIONS,
      };
    const worker = new Worker(script, {
      eval: true,
      workerData,
      name: "rpt-batch-import",
      execArgv: workerExecArgv(),
    });
    this.worker = worker;
    this.ready = false;

    worker.on("message", (message: unknown) => {
      if (this.worker !== worker) {
        return;
      }
      const msg = message as { type?: string; id?: number } & Record<string, unknown>;
      if (msg?.type === "ready") {
        this.ready = true;
        if (this.job && !this.job.sent) {
          this.sendJob(this.job);
        }
        return;
      }
      if (msg?.type === "init-error") {
        const job = this.job;
        this.killWorker();
        if (job) {
          this.settle(job, () =>
            job.reject(
              new BatchWorkerUnavailableError(
                `batch import worker failed to load the import wasm: ${String(msg.error ?? "unknown error")}`
              )
            )
          );
        }
        return;
      }
      if (msg?.type === "result") {
        const job = this.job;
        if (job && job.id === msg.id) {
          this.settle(job, () => job.resolve(msg as unknown as BatchWorkerResultMessage));
        }
      }
    });

    worker.on("error", (err: Error) => {
      if (this.worker !== worker) {
        return;
      }
      const job = this.job;
      const wasReady = this.ready;
      this.killWorker();
      if (job) {
        const message = `batch import worker failed: ${err instanceof Error ? err.message : String(err)}`;
        this.settle(job, () =>
          job.reject(
            wasReady ? new Error(message) : new BatchWorkerUnavailableError(message)
          )
        );
      }
    });

    worker.on("exit", (code: number) => {
      if (this.worker !== worker) {
        return;
      }
      const job = this.job;
      const wasReady = this.ready;
      this.killWorker();
      if (job) {
        const message = wasReady
          ? `batch import worker exited unexpectedly (code ${code})`
          : `batch import worker exited before ready (code ${code})`;
        this.settle(job, () =>
          job.reject(wasReady ? new Error(message) : new BatchWorkerUnavailableError(message))
        );
      }
    });
  }

  private sendJob(job: WorkerJob): void {
    const worker = this.worker;
    if (!worker) {
      this.settle(job, () =>
        job.reject(new BatchWorkerUnavailableError("batch import worker is not running"))
      );
      return;
    }
    job.sent = true;
    try {
      worker.postMessage({ ...job.payload, id: job.id });
    } catch (err) {
      this.settle(job, () =>
        job.reject(
          new BatchWorkerUnavailableError(
            `cannot send to batch import worker: ${err instanceof Error ? err.message : String(err)}`
          )
        )
      );
      this.killWorker();
    }
  }

  private settle(job: WorkerJob, action: () => void): void {
    if (job.settled) {
      return;
    }
    job.settled = true;
    if (job.timer) {
      clearTimeout(job.timer);
      job.timer = undefined;
    }
    if (this.job === job) {
      this.job = undefined;
    }
    action();
  }

  private killWorker(): void {
    const worker = this.worker;
    this.worker = undefined;
    this.ready = false;
    if (!worker) {
      return;
    }
    worker.removeAllListeners();
    // Swallow late error events while the terminated thread unwinds.
    worker.on("error", () => undefined);
    void worker.terminate().catch(() => undefined);
  }
}
