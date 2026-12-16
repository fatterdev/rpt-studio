// Client-side /playground/: load a .rpts template and optional JSON data,
// render HTML into a sandboxed iframe and download a byte-direct PDF.
//
// Everything runs in the browser: no upload, no persistence, no external
// request. The runtime glue is imported from the same origin with
// import.meta.env.BASE_URL and the wasm bytes are passed to
// createRuntime({ wasm }) — no fetch of a module default, no eval/new Function.
//
// Failures are explicit: invalid JSON, an invalid IR document, an unsupported
// schemaVersion, a missing image asset or a runtime that is not part of the
// build each produce an error box and a diagnostics entry. The preview is never
// silently blank.

type PlaygroundState = "loading" | "rendering" | "ready" | "error" | "unavailable";
type Severity = "error" | "warning";

type Diagnostic = {
  severity: Severity;
  code?: string;
  nodeId?: string;
  path?: string;
  fieldPath?: string;
  message: string;
  hint?: string;
};

type HtmlResult = {
  ok: boolean;
  html: string;
  warnings: unknown;
  errors: unknown;
};

type PdfResult = {
  ok: boolean;
  bytes: Uint8Array;
  warnings: unknown;
  errors: unknown;
};

type Runtime = {
  supportedFormatVersions: string[];
  renderToHtml(
    template: unknown,
    data: unknown,
    options?: { assets?: Record<string, Uint8Array | string> }
  ): HtmlResult;
  renderToPdf(
    template: unknown,
    data: unknown,
    options?: { assets?: Record<string, Uint8Array | string> }
  ): PdfResult;
  sampleData(template: unknown): unknown;
};

type RuntimeModule = {
  createRuntime(options?: { wasm?: Uint8Array }): Promise<Runtime>;
};

type Preset = {
  id: string;
  title: string;
  source: string;
  dataSource: string;
  template: unknown;
  data: unknown;
};

type TemplateParseResult =
  | { ok: true; template: unknown }
  | { ok: false; code: string; message: string };

type DataParseResult = { ok: true; data: unknown } | { ok: false; message: string };

const MAX_FILE_BYTES = 5 * 1024 * 1024;

function byId<T extends HTMLElement>(id: string): T {
  const element = document.getElementById(id);
  if (!element) throw new Error(`playground: missing #${id}`);
  return element as T;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The runtime throws strings (wasm-bindgen), not always Error objects. */
function messageOf(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  try {
    return JSON.stringify(error);
  } catch {
    return String(error);
  }
}

function escapeHtml(value: string): string {
  const replacements: Record<string, string> = {
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;",
  };
  return value.replace(/[&<>"']/g, (character) => replacements[character] ?? character);
}

function isPdf(bytes: Uint8Array): boolean {
  return (
    bytes.length >= 5 &&
    bytes[0] === 0x25 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x44 &&
    bytes[3] === 0x46 &&
    bytes[4] === 0x2d
  );
}

function asDiagnostics(value: unknown, fallback: Severity): Diagnostic[] {
  if (!Array.isArray(value)) return [];
  return value.map((entry): Diagnostic => {
    if (typeof entry === "string") return { severity: fallback, message: entry };
    if (!isRecord(entry)) return { severity: fallback, message: String(entry) };
    const severity: Severity =
      entry.severity === "error" ? "error" : entry.severity === "warning" ? "warning" : fallback;
    return {
      severity,
      code: typeof entry.code === "string" ? entry.code : undefined,
      nodeId: typeof entry.nodeId === "string" ? entry.nodeId : undefined,
      path: typeof entry.path === "string" ? entry.path : undefined,
      fieldPath: typeof entry.fieldPath === "string" ? entry.fieldPath : undefined,
      message: typeof entry.message === "string" ? entry.message : "No message.",
    };
  });
}

function hintFor(code: string | undefined): string | undefined {
  switch (code) {
    case "image.asset":
      return "This playground cannot load external image assets. Embed the image as a data: URI or use a self-contained template.";
    case "value.required":
      return "Add the required value to the data JSON; the data model reference lists the declared fields.";
    case "value.missing":
      return "An optional value is absent: the runtime renders the explicit empty value.";
    case "pdf.glyphs":
      return "The byte-direct PDF uses base-14 fonts; characters outside WinAnsi render as ?.";
    default:
      return undefined;
  }
}

function readPreset(): Preset | null {
  const element = document.getElementById("playground-preset");
  if (!element?.textContent) return null;
  try {
    const value: unknown = JSON.parse(element.textContent);
    if (!isRecord(value)) return null;
    return {
      id: typeof value.id === "string" ? value.id : "periods",
      title: typeof value.title === "string" ? value.title : "Sample",
      source: typeof value.source === "string" ? value.source : "samples/periods/report.rpts",
      dataSource:
        typeof value.dataSource === "string"
          ? value.dataSource
          : "samples/periods/sample-data.json",
      template: value.template,
      data: value.data,
    };
  } catch {
    return null;
  }
}

const root = byId<HTMLElement>("playground");
const statusElement = byId<HTMLParagraphElement>("playground-status");
const errorElement = byId<HTMLDivElement>("playground-error");
const preview = byId<HTMLIFrameElement>("playground-preview");
const previewFallback = byId<HTMLParagraphElement>("playground-preview-fallback");
const diagnosticsCounts = byId<HTMLParagraphElement>("playground-diagnostic-counts");
const diagnosticsList = byId<HTMLUListElement>("playground-diagnostic-list");
const summary = byId<HTMLParagraphElement>("playground-summary");
const fileInput = byId<HTMLInputElement>("playground-rpts");
const dataInput = byId<HTMLInputElement>("playground-data-file");
const dataTextarea = byId<HTMLTextAreaElement>("playground-data");
const renderButton = byId<HTMLButtonElement>("playground-render");
const pdfButton = byId<HTMLButtonElement>("playground-pdf");
const resetButton = byId<HTMLButtonElement>("playground-reset");
const dropZone = byId<HTMLElement>("playground-drop");

const preset = readPreset();

let template: unknown = null;
let templateName = "";
let pdfBytes: Uint8Array | null = null;
let runtime: Runtime | null = null;
let runtimePromise: Promise<Runtime> | null = null;

function setState(state: PlaygroundState, message: string): void {
  root.dataset.state = state;
  statusElement.textContent = message;
}

function dedupeDiagnostics(diagnostics: Diagnostic[]): Diagnostic[] {
  const seen = new Set<string>();
  return diagnostics.filter((diagnostic) => {
    const key = [
      diagnostic.severity,
      diagnostic.code ?? "",
      diagnostic.nodeId ?? "",
      diagnostic.path ?? "",
      diagnostic.fieldPath ?? "",
      diagnostic.message,
    ].join("\u0000");
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function setDiagnostics(diagnostics: Diagnostic[]): void {
  const unique = dedupeDiagnostics(diagnostics);
  const errors = unique.filter((diagnostic) => diagnostic.severity === "error").length;
  const warnings = unique.length - errors;

  diagnosticsCounts.textContent =
    unique.length === 0
      ? "No diagnostics. The template rendered cleanly."
      : `${errors} error${errors === 1 ? "" : "s"} · ${warnings} warning${
          warnings === 1 ? "" : "s"
        }`;
  diagnosticsList.replaceChildren();

  if (unique.length === 0) {
    const empty = document.createElement("li");
    empty.className = "pg-diag pg-diag-empty";
    empty.textContent = "No diagnostics.";
    diagnosticsList.append(empty);
    return;
  }

  for (const diagnostic of unique) {
    const item = document.createElement("li");
    item.className = `pg-diag pg-diag-${diagnostic.severity}`;

    const header = document.createElement("p");
    header.className = "pg-diag-header";
    const severity = document.createElement("span");
    severity.className = "pg-diag-severity";
    severity.textContent = diagnostic.severity === "error" ? "Error" : "Warning";
    header.append(severity);
    if (diagnostic.code) {
      const code = document.createElement("code");
      code.className = "pg-diag-code";
      code.textContent = diagnostic.code;
      header.append(code);
    }
    item.append(header);

    const message = document.createElement("span");
    message.className = "pg-diag-message";
    message.textContent = diagnostic.message;
    item.append(message);

    const where = [
      diagnostic.nodeId ? `node ${diagnostic.nodeId}` : null,
      diagnostic.path ? `path ${diagnostic.path}` : null,
      diagnostic.fieldPath ? `field ${diagnostic.fieldPath}` : null,
    ]
      .filter(Boolean)
      .join(" · ");
    if (where) {
      const location = document.createElement("span");
      location.className = "pg-diag-where";
      location.textContent = where;
      item.append(location);
    }

    const hint = diagnostic.hint ?? hintFor(diagnostic.code);
    if (hint) {
      const hintElement = document.createElement("span");
      hintElement.className = "pg-diag-hint";
      hintElement.textContent = hint;
      item.append(hintElement);
    }

    diagnosticsList.append(item);
  }
}

function errorDocument(message: string): string {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Preview unavailable</title>
<style>
  body { margin: 0; padding: 2rem; background: #fff; color: #1f2937; font: 16px/1.55 system-ui, -apple-system, "Segoe UI", Roboto, Arial, sans-serif; }
  h1 { margin: 0 0 0.5rem; font-size: 1.35rem; }
  p { margin: 0 0 0.75rem; max-width: 60ch; }
  code { font-family: ui-monospace, SFMono-Regular, Consolas, monospace; font-size: 0.9em; }
</style>
</head>
<body>
<h1>Preview unavailable</h1>
<p>${escapeHtml(message)}</p>
<p>Fix the template or the data and render again; the diagnostics panel lists every error.</p>
</body>
</html>`;
}

function showPreview(html: string): void {
  previewFallback.hidden = true;
  preview.hidden = false;
  preview.srcdoc = html;
}

function showPreviewError(message: string): void {
  previewFallback.hidden = true;
  preview.hidden = false;
  preview.srcdoc = errorDocument(message);
}

function clearError(): void {
  errorElement.hidden = true;
  errorElement.textContent = "";
}

function showError(message: string, diagnostics: Diagnostic[]): void {
  errorElement.hidden = false;
  errorElement.textContent = message;
  pdfBytes = null;
  pdfButton.disabled = true;
  setDiagnostics(diagnostics);
  setState("error", "Render failed. See the error and the diagnostics below.");
  showPreviewError(message);
}

function parseTemplate(text: string, name: string): TemplateParseResult {
  let value: unknown;
  try {
    value = JSON.parse(text.replace(/^\uFEFF/, ""));
  } catch (error) {
    return {
      ok: false,
      code: "playground.invalid-json",
      message: `The file ${name} is not valid JSON: ${messageOf(error)}`,
    };
  }
  if (!isRecord(value)) {
    return {
      ok: false,
      code: "playground.invalid-ir",
      message: `The file ${name} is valid JSON but not a .rpts template: the document root must be a JSON object.`,
    };
  }
  if (typeof value.schemaVersion !== "string") {
    return {
      ok: false,
      code: "playground.invalid-ir",
      message: `The file ${name} is not a .rpts template: schemaVersion must be a string (for example "2").`,
    };
  }
  if (!isRecord(value.document)) {
    return {
      ok: false,
      code: "playground.invalid-ir",
      message: `The file ${name} is not a .rpts template: the document tree is missing.`,
    };
  }
  return { ok: true, template: value };
}

function parseData(): DataParseResult {
  const text = dataTextarea.value.trim();
  if (!text) return { ok: true, data: null };
  try {
    return { ok: true, data: JSON.parse(text.replace(/^\uFEFF/, "")) };
  } catch (error) {
    return { ok: false, message: `The data is not valid JSON: ${messageOf(error)}` };
  }
}

async function readTextFile(file: File): Promise<string> {
  if (file.size > MAX_FILE_BYTES) {
    throw new Error(
      `The file ${file.name} is ${(file.size / (1024 * 1024)).toFixed(
        1
      )} MiB; the playground accepts up to 5 MiB.`
    );
  }
  return await file.text();
}

function nextFrame(): Promise<void> {
  return new Promise((resolve) => {
    window.requestAnimationFrame(() => resolve());
  });
}

function getRuntime(): Promise<Runtime> {
  if (runtime) return Promise.resolve(runtime);
  if (!runtimePromise) {
    runtimePromise = (async () => {
      const configuredBase = import.meta.env.BASE_URL || "/";
      const base = configuredBase.endsWith("/") ? configuredBase : `${configuredBase}/`;
      const moduleUrl = new URL(`${base}playground/runtime/index.js`, window.location.origin).href;
      const wasmUrl = new URL(`${base}playground/runtime/rpt-runtime.wasm`, window.location.origin).href;

      const module = (await import(/* @vite-ignore */ moduleUrl)) as RuntimeModule;
      if (typeof module.createRuntime !== "function") {
        throw new Error("the runtime module does not export createRuntime");
      }
      const response = await fetch(wasmUrl);
      if (!response.ok) {
        throw new Error(`the wasm request failed with HTTP ${response.status}`);
      }
      const wasm = new Uint8Array(await response.arrayBuffer());
      const created = await module.createRuntime({ wasm });
      runtime = created;
      return created;
    })().catch((error: unknown) => {
      runtimePromise = null;
      throw error;
    });
  }
  return runtimePromise;
}

function pdfFileName(): string {
  const record = isRecord(template) ? template : null;
  const meta = record && isRecord(record.meta) ? record.meta : null;
  const name =
    meta && typeof meta.name === "string" && meta.name.trim()
      ? meta.name
      : templateName.replace(/\.rpts$/i, "");
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^[-.]+|[-.]+$/g, "");
  return `${slug || "report"}.pdf`;
}

function downloadPdf(): void {
  if (!pdfBytes) return;
  const blob = new Blob([pdfBytes.slice()], { type: "application/pdf" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = pdfFileName();
  anchor.rel = "noopener";
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  setState("ready", `PDF download started (${(pdfBytes.length / 1024).toFixed(1)} KiB).`);
}

function updateSummary(diagnostics: Diagnostic[], pdfOk: boolean, pdfSize: number): void {
  const unique = dedupeDiagnostics(diagnostics);
  const record = isRecord(template) ? template : {};
  const version = typeof record.schemaVersion === "string" ? record.schemaVersion : "?";
  const layout = typeof record.layout === "string" ? record.layout : "flow";
  const errors = unique.filter((diagnostic) => diagnostic.severity === "error").length;
  const warnings = unique.length - errors;
  const pdfText = pdfOk ? `${(pdfSize / 1024).toFixed(1)} KiB PDF` : "PDF unavailable";
  summary.textContent =
    `${templateName || "template"} · schemaVersion ${version} · ${layout} layout · ` +
    `${warnings} warning${warnings === 1 ? "" : "s"} · ${errors} error${
      errors === 1 ? "" : "s"
    } · ${pdfText}`;
}

async function renderCurrent(): Promise<void> {
  if (template === null) {
    const message = "No template loaded. Choose a .rpts file or load the sample.";
    showError(message, [{ severity: "error", code: "playground.no-template", message }]);
    return;
  }

  const dataResult = parseData();
  if (!dataResult.ok) {
    showError(dataResult.message, [
      { severity: "error", code: "playground.invalid-data-json", message: dataResult.message },
    ]);
    return;
  }

  clearError();
  setState("loading", "Loading the WASM runtime…");

  let activeRuntime: Runtime;
  try {
    activeRuntime = await getRuntime();
  } catch (error) {
    const message =
      `The playground runtime could not be loaded: ${messageOf(error)}. ` +
      "Build it with `cd extension && npm run bootstrap && npm run build:wasm:web`, then rebuild the site.";
    showError(message, [
      { severity: "error", code: "playground.runtime-unavailable", message },
    ]);
    return;
  }

  const schemaVersion =
    isRecord(template) && typeof template.schemaVersion === "string" ? template.schemaVersion : "";
  if (!activeRuntime.supportedFormatVersions.includes(schemaVersion)) {
    const message =
      `Unsupported .rpts schemaVersion "${schemaVersion}". This runtime supports ` +
      `${activeRuntime.supportedFormatVersions.join(", ")}.`;
    showError(message, [
      { severity: "error", code: "playground.unsupported-version", message },
    ]);
    return;
  }

  setState("rendering", "Rendering…");
  await nextFrame();

  let htmlResult: HtmlResult;
  try {
    htmlResult = activeRuntime.renderToHtml(template, dataResult.data, { assets: {} });
  } catch (error) {
    const message = `The runtime rejected the template: ${messageOf(error)}`;
    showError(message, [{ severity: "error", code: "playground.render-error", message }]);
    return;
  }

  let pdfResult: PdfResult | null = null;
  let pdfFailure: string | null = null;
  try {
    pdfResult = activeRuntime.renderToPdf(template, dataResult.data, { assets: {} });
  } catch (error) {
    pdfFailure = messageOf(error);
  }

  const diagnostics: Diagnostic[] = [
    ...asDiagnostics(htmlResult.warnings, "warning"),
    ...asDiagnostics(htmlResult.errors, "error"),
    ...(pdfResult
      ? [...asDiagnostics(pdfResult.warnings, "warning"), ...asDiagnostics(pdfResult.errors, "error")]
      : []),
  ];
  if (pdfFailure) {
    diagnostics.push({
      severity: "error",
      code: "playground.pdf-error",
      message: `The PDF render failed: ${pdfFailure}`,
    });
  }

  const htmlOk =
    htmlResult.ok === true && typeof htmlResult.html === "string" && htmlResult.html.length > 0;
  const pdfOk =
    pdfResult !== null &&
    pdfResult.ok === true &&
    pdfResult.bytes instanceof Uint8Array &&
    isPdf(pdfResult.bytes);

  pdfBytes = pdfOk ? pdfResult.bytes : null;
  pdfButton.disabled = !pdfOk;
  updateSummary(diagnostics, pdfOk, pdfOk ? pdfResult.bytes.length : 0);
  setDiagnostics(diagnostics);

  if (htmlOk) {
    showPreview(htmlResult.html);
    const errorCount = diagnostics.filter((diagnostic) => diagnostic.severity === "error").length;
    const warningCount = diagnostics.length - errorCount;
    if (!pdfOk) {
      errorElement.hidden = false;
      errorElement.textContent =
        "The HTML preview rendered, but the PDF could not be generated. See the diagnostics for the PDF error.";
      setState("ready", "Preview ready, but the PDF is unavailable. See the diagnostics.");
    } else if (errorCount > 0) {
      setState(
        "ready",
        `Preview ready with ${errorCount} error${errorCount === 1 ? "" : "s"} (the PDF is still available).`
      );
    } else if (warningCount > 0) {
      setState(
        "ready",
        `Preview ready with ${warningCount} warning${warningCount === 1 ? "" : "s"}.`
      );
    } else {
      setState("ready", "Preview ready.");
    }
    return;
  }

  const firstError =
    diagnostics.find((diagnostic) => diagnostic.severity === "error")?.message ??
    "The runtime returned no HTML preview.";
  showError(`Render failed: ${firstError}`, diagnostics);
}

async function applyTemplateFile(file: File): Promise<void> {
  templateName = file.name;
  clearError();

  if (/\.rptz$/i.test(file.name)) {
    template = null;
    const message =
      "This playground accepts .rpts templates, not .rptz containers. Unseal the reportset in the extension and load the .rpts document.";
    showError(message, [
      { severity: "error", code: "playground.unsupported-file", message },
    ]);
    return;
  }

  let text: string;
  try {
    text = await readTextFile(file);
  } catch (error) {
    template = null;
    const message = messageOf(error);
    showError(message, [{ severity: "error", code: "playground.file-error", message }]);
    return;
  }

  const parsed = parseTemplate(text, file.name);
  if (!parsed.ok) {
    template = null;
    showError(parsed.message, [
      { severity: "error", code: parsed.code, message: parsed.message },
    ]);
    return;
  }

  template = parsed.template;
  await renderCurrent();
}

async function applyDataFile(file: File): Promise<void> {
  let text: string;
  try {
    text = await readTextFile(file);
  } catch (error) {
    const message = messageOf(error);
    showError(message, [{ severity: "error", code: "playground.file-error", message }]);
    return;
  }
  dataTextarea.value = text;
  try {
    JSON.parse(text);
  } catch (error) {
    const message = `The data file ${file.name} is not valid JSON: ${messageOf(error)}`;
    showError(message, [
      { severity: "error", code: "playground.invalid-data-json", message },
    ]);
    return;
  }
  if (template !== null) {
    await renderCurrent();
  } else {
    setState("ready", "Data loaded. Choose a .rpts template to render.");
  }
}

async function loadPreset(): Promise<void> {
  if (!preset) {
    const message = "The embedded periods sample is missing from this build. Load a .rpts file instead.";
    showError(message, [{ severity: "error", code: "playground.preset-missing", message }]);
    return;
  }
  template = preset.template;
  templateName = preset.source;
  dataTextarea.value = JSON.stringify(preset.data, null, 2);
  await renderCurrent();
}

function init(): void {
  fileInput.addEventListener("change", () => {
    const file = fileInput.files?.[0];
    fileInput.value = "";
    if (file) void applyTemplateFile(file);
  });

  dataInput.addEventListener("change", () => {
    const file = dataInput.files?.[0];
    dataInput.value = "";
    if (file) void applyDataFile(file);
  });

  renderButton.addEventListener("click", () => {
    void renderCurrent();
  });

  resetButton.addEventListener("click", () => {
    void loadPreset();
  });

  pdfButton.addEventListener("click", () => {
    downloadPdf();
  });

  for (const eventName of ["dragenter", "dragover"] as const) {
    dropZone.addEventListener(eventName, (event) => {
      event.preventDefault();
      dropZone.classList.add("is-dragover");
    });
  }
  dropZone.addEventListener("dragleave", (event) => {
    event.preventDefault();
    dropZone.classList.remove("is-dragover");
  });
  dropZone.addEventListener("drop", (event) => {
    event.preventDefault();
    dropZone.classList.remove("is-dragover");
    const file = event.dataTransfer?.files?.[0];
    if (file) void applyTemplateFile(file);
  });

  // Dropping a file outside the drop zone must not navigate away from the page.
  document.addEventListener("dragover", (event) => event.preventDefault());
  document.addEventListener("drop", (event) => {
    if (!dropZone.contains(event.target as Node | null)) event.preventDefault();
  });

  if (root.dataset.runtimeAvailable !== "true") {
    setState(
      "unavailable",
      "The web runtime is not part of this build. Build it and rebuild the site to render the sample."
    );
    return;
  }

  void loadPreset();
}

init();
