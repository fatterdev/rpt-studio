import { Previewer, registerHandlers } from "pagedjs";
import { ProjectIR, pageSetupCss } from "../../../src/ir";
import { renderIrToHtml, exprEvaluatorReady, type RenderDiagnostic } from "../shared/renderIr";
import { PageTokensHandler } from "../../../runtime/src/pageTokens";
import { ensureExprEvaluator } from "../shared/runtimeClient";
import { setPreviewLocale, t } from "./strings";
import {
  PreviewLogEntry,
  mergePreviewLog,
  previewLogGoToBlock,
  summarizePreviewLog,
} from "../../../src/previewLog";
import "../shared/tokens.css";
import "../shared/renderIr.css";
import "./styles.css";

// Flow body page tokens (docs/FORMAT.md §Page tokens, D014 / WP14): the
// preview is a consumption surface — the stateless `@rpt-studio/runtime`
// handler resolves `{page}`/`{pages}` against the chunker's page cursor after
// rendering. One registration for the bundle; the handler is stateless.
registerHandlers(PageTokensHandler);

declare function acquireVsCodeApi(): {
  postMessage(message: unknown): void;
};
const vscode = acquireVsCodeApi();

interface HostMessage {
  type: "render" | "pdfResult" | "renderLog";
  ir?: ProjectIR;
  /** External image assets (v2 `image.source` paths): path -> base64. */
  assets?: Record<string, string>;
  /** Sample data for the print surface (D017 / WP31). */
  sample?: unknown;
  /** Webview URI of the expression engine's wasm (D014 / WP5). */
  wasmUri?: string;
  /** UI locale (D017 / WP31). */
  locale?: string;
  ok?: boolean;
  path?: string;
  message?: string;
  /** PDF writer warning count (docs/RUNTIME.md). */
  warnings?: number;
  cancelled?: boolean;
  /** Host-measured stages (D020 / WP39). */
  log?: PreviewLogEntry[];
  entries?: PreviewLogEntry[];
}

let lastIr: ProjectIR | undefined;
let lastAssets: Record<string, string> = {};
let lastSample: unknown;
let pageCount = 0;
let currentPage = 1;
let pdfBusy = false;
let hostLog: PreviewLogEntry[] = [];
let logVisible = false;
let lastEntries: PreviewLogEntry[] = [];

const reduceMotion = (): boolean =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function toolbar(): {
  root: HTMLElement;
  previous: HTMLButtonElement;
  next: HTMLButtonElement;
  counter: HTMLElement;
  print: HTMLButtonElement;
  pdf: HTMLButtonElement;
  log: HTMLButtonElement;
} {
  const root = document.createElement("div");
  root.className = "rs-print-toolbar";
  root.setAttribute("role", "toolbar");
  root.setAttribute("aria-label", t("toolbar"));

  const previous = document.createElement("button");
  previous.type = "button";
  previous.className = "rs-toolbar-btn rs-toolbar-nav";
  previous.textContent = "‹";
  previous.setAttribute("aria-label", t("previousPage"));
  previous.title = t("previousPage");

  const counter = document.createElement("span");
  counter.className = "rs-toolbar-page";
  counter.setAttribute("aria-live", "polite");
  counter.setAttribute("aria-atomic", "true");

  const next = document.createElement("button");
  next.type = "button";
  next.className = "rs-toolbar-btn rs-toolbar-nav";
  next.textContent = "›";
  next.setAttribute("aria-label", t("nextPage"));
  next.title = t("nextPage");

  const spacer = document.createElement("span");
  spacer.className = "rs-toolbar-spacer";

  const print = document.createElement("button");
  print.type = "button";
  print.className = "rs-toolbar-btn rs-toolbar-primary";
  print.textContent = t("print");
  print.title = t("printTitle");

  const pdf = document.createElement("button");
  pdf.type = "button";
  pdf.className = "rs-toolbar-btn rs-toolbar-pdf";
  pdf.textContent = t("savePdf");
  pdf.title = t("savePdfTitle");

  const log = document.createElement("button");
  log.type = "button";
  log.className = "rs-toolbar-btn rs-toolbar-log";
  log.textContent = t("logs");
  log.title = t("logsTitle");
  log.setAttribute("aria-expanded", "false");
  log.setAttribute("aria-controls", "rs-preview-log");

  root.append(previous, counter, next, spacer, log, print, pdf);
  return { root, previous, next, counter, print, pdf, log };
}

function pageElements(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>(".rs-pages .pagedjs_page"));
}

function updateCounter(counter: HTMLElement): void {
  counter.textContent = t("pageOf", {
    page: Math.min(currentPage, Math.max(pageCount, 1)),
    pages: Math.max(pageCount, 1),
  });
}

// ── render log (D020 / WP39) ─────────────────────────────────────────────────
function logPanel(): HTMLElement {
  const section = document.createElement("section");
  section.id = "rs-preview-log";
  section.className = "rs-preview-log";
  section.hidden = true;
  section.setAttribute("aria-label", t("logTitle"));

  const header = document.createElement("div");
  header.className = "rs-log-header";
  const title = document.createElement("h2");
  title.className = "rs-log-title";
  title.textContent = t("logTitle");
  const copy = document.createElement("button");
  copy.type = "button";
  copy.className = "rs-log-action";
  copy.textContent = t("copyDiagnostics");
  copy.addEventListener("click", () => vscode.postMessage({ type: "copyDiagnostics" }));
  const output = document.createElement("button");
  output.type = "button";
  output.className = "rs-log-action";
  output.textContent = t("openOutputChannel");
  output.addEventListener("click", () => vscode.postMessage({ type: "openOutput" }));
  header.append(title, copy, output);

  const summary = document.createElement("p");
  summary.className = "rs-log-summary";
  const list = document.createElement("ul");
  list.className = "rs-log-list";
  section.append(header, summary, list);
  return section;
}

function paintLog(section: HTMLElement, entries: PreviewLogEntry[]): void {
  const summary = section.querySelector<HTMLElement>(".rs-log-summary");
  const list = section.querySelector<HTMLUListElement>(".rs-log-list");
  if (!summary || !list) {
    return;
  }
  const counts = summarizePreviewLog(entries);
  summary.textContent = t("logSummary", {
    errors: counts.errors,
    warnings: counts.warnings,
    ms: Math.round(counts.ms),
  });
  list.innerHTML = "";
  if (entries.length === 0) {
    const empty = document.createElement("li");
    empty.className = "rs-log-empty";
    empty.textContent = t("logEmpty");
    list.appendChild(empty);
    return;
  }
  for (const entry of entries) {
    const item = document.createElement("li");
    item.className = `rs-log-entry rs-log-entry--${entry.level}`;
    const stage = document.createElement("span");
    stage.className = "rs-log-stage";
    stage.textContent = entry.stage;
    const timing = document.createElement("span");
    timing.className = "rs-log-ms";
    timing.textContent =
      typeof entry.ms === "number" ? `${Math.round(entry.ms)} ms` : "";
    const meta = document.createElement("span");
    meta.className = "rs-log-meta";
    meta.textContent = [entry.code, entry.nodeId].filter(Boolean).join(" · ");
    const message = document.createElement("span");
    message.className = "rs-log-message";
    message.textContent = entry.message;
    item.append(stage, timing, meta, message);
    const goTo = previewLogGoToBlock(entry);
    if (goTo) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "rs-log-goto";
      button.textContent = t("goToBlock");
      button.addEventListener("click", () =>
        vscode.postMessage({ type: "goToBlock", id: goTo.arguments[0] })
      );
      item.appendChild(button);
    }
    list.appendChild(item);
  }
}

function paintLastLog(): void {
  const section = document.getElementById("rs-preview-log");
  if (section) {
    paintLog(section, lastEntries);
  }
}

function goToPage(index: number): void {
  const pages = pageElements();
  if (pages.length === 0) {
    return;
  }
  const target = Math.max(0, Math.min(pages.length - 1, index));
  currentPage = target + 1;
  pages[target].scrollIntoView({
    block: "start",
    behavior: reduceMotion() ? "auto" : "smooth",
  });
}

function trackCurrentPage(counter: HTMLElement): void {
  let frame = 0;
  const update = (): void => {
    frame = 0;
    const pages = pageElements();
    if (pages.length === 0) {
      return;
    }
    const probe = window.scrollY + Math.min(window.innerHeight / 3, 240);
    let index = 0;
    for (let i = 0; i < pages.length; i++) {
      if (pages[i].getBoundingClientRect().top + window.scrollY <= probe) {
        index = i;
      }
    }
    const next = index + 1;
    if (next !== currentPage) {
      currentPage = next;
      updateCounter(counter);
    }
  };
  window.addEventListener(
    "scroll",
    () => {
      if (!frame) {
        frame = window.requestAnimationFrame(update);
      }
    },
    { passive: true }
  );
  update();
}

async function render(
  ir: ProjectIR,
  assets: Record<string, string>,
  sample: unknown
): Promise<void> {
  const host = document.getElementById("root");
  if (!host) {
    return;
  }
  host.innerHTML = "";
  currentPage = 1;
  pageCount = 0;

  const bar = toolbar();
  host.appendChild(bar.root);
  const log = logPanel();
  host.appendChild(log);
  bar.log.addEventListener("click", () => {
    logVisible = !logVisible;
    log.hidden = !logVisible;
    bar.log.setAttribute("aria-expanded", String(logVisible));
  });

  const status = document.createElement("div");
  status.className = "rs-preview-status";
  status.setAttribute("role", "status");
  status.textContent =
    sample === undefined
      ? t("statusPlaceholders", { name: ir.meta.name })
      : t("statusData", { name: ir.meta.name });
  host.appendChild(status);

  const pages = document.createElement("div");
  pages.className = "rs-pages";
  host.appendChild(pages);

  // Shared renderer (REWRITE-PLAN §4): the same renderIrToHtml powers the
  // canvas. The preview is the print surface, so it renders the sample data
  // when the host has it. Structured diagnostics (D018 / CE5) are surfaced in
  // the status bar — the preview never reports a failed render as valid.
  const diagnostics: RenderDiagnostic[] = [];
  const content = document.createElement("div");
  content.className = "rs-report";
  const renderStarted = performance.now();
  content.innerHTML = renderIrToHtml(ir, {
    mode: sample === undefined ? "design" : "data",
    sample,
    assets,
    onDiagnostic: (diagnostic) => diagnostics.push(diagnostic),
  });
  const renderMs = performance.now() - renderStarted;
  const errors = diagnostics.filter((diagnostic) => diagnostic.severity === "error");
  if (errors.length > 0) {
    status.textContent = t("statusErrors", {
      name: ir.meta.name,
      count: errors.length,
      first: errors[0].message,
    });
    status.classList.add("rs-preview-status--error");
    status.setAttribute("role", "alert");
  }

  const previewer = new Previewer();
  const paginateStarted = performance.now();
  await previewer.preview(content, [{ cssText: pageSetupCss(ir.pageSetup) }], pages);
  const paginateMs = performance.now() - paginateStarted;

  pageCount = pageElements().length;
  const localEntries: PreviewLogEntry[] = [
    {
      stage: "render",
      level: errors.length > 0 ? "error" : "info",
      ms: renderMs,
      message: `${diagnostics.length} diagnostic(s)`,
    },
    {
      stage: "paginate",
      level: "info",
      ms: paginateMs,
      message: `${pageCount} page(s)`,
    },
    ...diagnostics.map((diagnostic) => ({
      stage: "render",
      level: diagnostic.severity,
      code: diagnostic.code,
      nodeId: diagnostic.nodeId,
      message: diagnostic.message,
    })),
  ];
  lastEntries = mergePreviewLog(hostLog, localEntries);
  paintLog(log, lastEntries);
  const logCount = lastEntries.filter(
    (entry) => entry.level === "error" || entry.level === "warning"
  ).length;
  bar.log.textContent =
    logCount > 0 ? t("logsWithCount", { count: logCount }) : t("logs");
  vscode.postMessage({ type: "log", entries: localEntries });
  updateCounter(bar.counter);
  bar.previous.disabled = pageCount <= 1;
  bar.next.disabled = pageCount <= 1;
  bar.print.disabled = pageCount === 0;
  bar.pdf.disabled = pageCount === 0 || pdfBusy;

  bar.previous.addEventListener("click", () => {
    goToPage(currentPage - 2);
    updateCounter(bar.counter);
  });
  bar.next.addEventListener("click", () => {
    goToPage(currentPage);
    updateCounter(bar.counter);
  });
  bar.print.addEventListener("click", () => {
    try {
      window.print();
    } catch {
      status.textContent = t("printBlocked");
    }
  });
  bar.pdf.addEventListener("click", () => {
    if (pdfBusy) {
      return;
    }
    pdfBusy = true;
    bar.pdf.disabled = true;
    status.textContent = t("pdfBusy");
    vscode.postMessage({ type: "savePdf" });
  });

  trackCurrentPage(bar.counter);
}

window.addEventListener("message", (event: MessageEvent) => {
  const msg = event.data as HostMessage;
  if (msg.type === "pdfResult") {
    pdfBusy = false;
    const status = document.querySelector<HTMLElement>(".rs-preview-status");
    const pdf = document.querySelector<HTMLButtonElement>(".rs-print-toolbar .rs-toolbar-pdf");
    if (pdf) {
      pdf.disabled = pageCount === 0;
    }
    if (status) {
      if (msg.cancelled) {
        status.textContent =
          lastSample === undefined
            ? t("statusPlaceholders", { name: lastIr?.meta.name ?? "" })
            : t("statusData", { name: lastIr?.meta.name ?? "" });
      } else if (msg.ok) {
        const warnings = msg.warnings ? ` — ${t("warnings", { count: msg.warnings })}` : "";
        status.textContent = `${t("pdfSaved", { path: msg.path ?? "" })}${warnings}`;
      } else {
        status.textContent = t("pdfError", { message: msg.message ?? "" });
      }
    }
    return;
  }
  if (msg.type === "renderLog") {
    lastEntries = [...lastEntries, ...(msg.entries ?? [])];
    paintLastLog();
    return;
  }
  if (msg.type === "render" && msg.ir) {
    if (msg.locale) {
      setPreviewLocale(msg.locale);
      document.documentElement.lang = msg.locale;
    }
    lastIr = msg.ir;
    lastAssets = msg.assets ?? {};
    lastSample = msg.sample;
    hostLog = msg.log ?? [];
    // The expression engine loads asynchronously (D014 / WP5). Wait for it
    // before the first render when it is not ready yet, so the print surface
    // never flashes an unevaluated pass and never re-chunks twice.
    const ready = exprEvaluatorReady();
    ensureExprEvaluator(msg.wasmUri).then(() => {
      if (!ready && lastIr) {
        void render(lastIr, lastAssets, lastSample);
      }
    });
    if (ready) {
      void render(msg.ir, lastAssets, lastSample);
    }
  }
});
vscode.postMessage({ type: "ready" });
