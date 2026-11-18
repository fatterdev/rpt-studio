import { Previewer, registerHandlers } from "pagedjs";
import { ProjectIR, pageSetupCss } from "../../../src/ir";
import { renderIrToHtml, exprEvaluatorReady } from "../shared/renderIr";
import { PageTokensHandler } from "../../../runtime/src/pageTokens";
import { ensureExprEvaluator } from "../shared/runtimeClient";
import { setPreviewLocale, t } from "./strings";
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
  type: "render" | "pdfResult";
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
}

let lastIr: ProjectIR | undefined;
let lastAssets: Record<string, string> = {};
let lastSample: unknown;
let pageCount = 0;
let currentPage = 1;
let pdfBusy = false;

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

  root.append(previous, counter, next, spacer, print, pdf);
  return { root, previous, next, counter, print, pdf };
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

  // Shared renderer: the same renderIrToHtml powers the
  // canvas. The preview is the print surface, so it renders the sample data
  // when the host has it; a data-less report keeps the honest placeholders.
  const content = document.createElement("div");
  content.className = "rs-report";
  content.innerHTML = renderIrToHtml(ir, {
    mode: sample === undefined ? "design" : "data",
    sample,
    assets,
  });

  const previewer = new Previewer();
  await previewer.preview(content, [{ cssText: pageSetupCss(ir.pageSetup) }], pages);

  pageCount = pageElements().length;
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
  if (msg.type === "render" && msg.ir) {
    if (msg.locale) {
      setPreviewLocale(msg.locale);
      document.documentElement.lang = msg.locale;
    }
    lastIr = msg.ir;
    lastAssets = msg.assets ?? {};
    lastSample = msg.sample;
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
