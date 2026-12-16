import { createRequire } from "node:module";
import * as path from "node:path";
import * as vscode from "vscode";
import type { ProjectIR } from "./ir";
import { uiLocale, uiText } from "./locale";

// The runtime wasm facade (nodejs build) lives under <extension>/vendor/rpt-runtime
// and is required at runtime, same pattern as the exporters/importers facades.
interface RptRuntimeWasm {
  supported_format_versions(): string;
  sample_data(irJson: string): string;
  load_bytes(bytes: Uint8Array): string;
  render_to_html(irJson: string, dataJson: string, optionsJson: string): string;
  render_to_pdf(
    irJson: string,
    dataJson: string,
    optionsJson: string
  ): {
    ok: boolean;
    bytes: Uint8Array;
    warnings: string;
    errors: string;
  };
}

function loadRuntimeWasm(extensionUri: vscode.Uri): RptRuntimeWasm {
  return createRequire(
    path.join(extensionUri.fsPath, "vendor", "rpt-runtime", "package.json")
  )(".");
}

// JSON embedded into <script> blocks: `<` must not close the script tag.
function scriptJson(value: unknown): string {
  return JSON.stringify(value, null, 2).replace(/</g, "\\u003c");
}

const PAGEDJS_CDN =
  "https://cdn.jsdelivr.net/npm/pagedjs@0.4.3/dist/paged.polyfill.js";

const SAMPLE_HTML = (
  ir: ProjectIR,
  data: unknown,
  pagedjsUrl = "./paged.polyfill.js"
): string => `<!doctype html>
<html lang="${uiLocale()}">
<head>
  <meta charset="utf-8">
  <title>${ir.meta.name} — ${uiText("rpt-studio runtime sample", "esempio runtime rpt-studio")}</title>
  <style>
    body { font-family: system-ui, sans-serif; margin: 2rem; }
    .btn { position: fixed; top: 1rem; z-index: 10; padding: 0.5rem 1rem; }
    #printBtn { right: 1rem; }
    #pdfBtn { right: 11rem; }
  </style>
  <script>window.PagedConfig = { auto: false };</script>
  <script src="${pagedjsUrl}"></script>
</head>
<body>
  <button id="pdfBtn" class="btn" type="button">${uiText("Download PDF (v2)", "Scarica PDF (v2)")}</button>
  <button id="printBtn" class="btn" type="button" onclick="window.print()">${uiText("Print / PDF", "Stampa / PDF")}</button>
  <div id="root">${uiText("Rendering…", "Generazione…")}</div>
  <script type="module">
    import { createRuntime } from "./rpt-runtime.js";
    import { PageTokensHandler } from "./pageTokens.js";

    const template = ${scriptJson(ir)};
    const data = ${scriptJson(data)};
    // D020 / WP44: the reportset's external images travel in assets.json; the
    // sample must pass them or a report with pictures fails image.asset.
    let assets = {};
    try {
      assets = await (await fetch("./assets.json")).json();
    } catch {
      assets = {};
    }

    try {
      const runtime = await createRuntime();
      const result = runtime.renderToHtml(template, data, { assets });
      for (const warning of result.warnings) {
        console.warn("[rpt-studio]", warning.code, warning.nodeId, warning.message);
      }
      if (!result.ok) {
        for (const error of result.errors) {
          console.error("[rpt-studio]", error.code, error.nodeId, error.message);
        }
        document.getElementById("root").textContent =
          ${JSON.stringify(uiText("Render failed: ", "Rendering non riuscito: "))} +
          result.errors.map((error) => error.code + ": " + error.message).join("; ");
        return;
      }
      // Flow body page tokens (docs/FORMAT.md §Page tokens): the stateless
      // handler resolves \`{page}\`/\`{pages}\` against the chunker's cursor.
      window.Paged.registerHandlers(PageTokensHandler);
      const flow = await new window.Paged.Previewer().preview(result.html);
      console.log("[rpt-studio] rendered " + flow.pages.length + " page(s).");

      // v2: byte-direct PDF from the WASM engine — no print pipeline involved.
      document.getElementById("pdfBtn").onclick = () => {
        const pdf = runtime.renderToPdf(template, data, { assets });
        for (const warning of pdf.warnings) {
          console.warn("[rpt-studio pdf]", warning.code, warning.nodeId, warning.message);
        }
        if (!pdf.ok) {
          console.error("[rpt-studio pdf]", pdf.errors);
          return;
        }
        const url = URL.createObjectURL(new Blob([pdf.bytes], { type: "application/pdf" }));
        const a = document.createElement("a");
        a.href = url;
        a.download = "report.pdf";
        a.click();
        URL.revokeObjectURL(url);
      };
    } catch (err) {
      document.getElementById("root").textContent =
        ${JSON.stringify(uiText("Render failed: ", "Rendering non riuscito: "))} + err;
    }
  </script>
</body>
</html>
`;

const SAMPLE_README = (versions: string): string => `# rpt-studio runtime bundle

A deployable client runtime for the reportset in this folder: the WASM
interpreter (\`rpt-runtime.wasm\`), its ESM glue (\`rpt-runtime.js\`), the
dependency-free page-token module (\`pageTokens.js\`), the local Paged.js
polyfill (\`paged.polyfill.js\`), the template (\`template.rpts\`), its sealed
alternative (\`template.rptz\`), the reportset's external images
(\`assets.json\`) plus a runnable sample (\`index.html\`).

Supported format versions: \`${versions}\`.

## Run the sample

The sample needs HTTP (browsers do not fetch WASM over \`file://\`) and ships
Paged.js locally, so it runs with no network access:

\`\`\`sh
npx serve .
\`\`\`

Open \`index.html\`:
- **Download PDF (v2)** — byte-direct PDF from the WASM engine
  (\`renderToPdf\`): deterministic output, no print dialog. Base-14 fonts
  (Latin/WinAnsi text).
- **Print / PDF** — the v1 pipeline (paginated HTML via Paged.js → browser
  print engine): browser-class typographic fidelity.

## Embed in your own web client

\`\`\`html
<script type="module">
  import { createRuntime } from "./rpt-runtime.js";

  const template = await (await fetch("./template.rpts")).json();
  const assets = await (await fetch("./assets.json")).json();
  const data = /* your payload, plain JSON */;
  const runtime = await createRuntime();
  const html = runtime.renderToHtml(template, data, { assets });
  console.log(html.warnings); // typed warnings - never silent
  document.getElementById("root").innerHTML = html.html;

  // Byte-direct PDF (v2) — returns { bytes: Uint8Array, warnings }.
  const pdf = runtime.renderToPdf(template, data, { assets });
  console.log(pdf.warnings);

  // Sealed reportset (D016): decode inside the WASM module, render directly.
  const sealed = await (await fetch("./template.rptz")).arrayBuffer();
  const loaded = runtime.loadBytes(new Uint8Array(sealed));
  const html2 = loaded.renderToHtml(loaded.sampleData ?? data);
  document.getElementById("root").innerHTML = html2.html;
</script>
\`\`\`

### Page numbers in the body

\`{page}\`/\`{pages}\` in body text resolve through \`renderToPdf\` (the engine
substitutes them after layout) and through Paged.js hosts that register the
page-token module before rendering:

\`\`\`html
<script type="module">
  import { PageTokensHandler } from "./pageTokens.js";
  window.Paged.registerHandlers(PageTokensHandler); // before preview()
</script>
\`\`\`

Direct browser print of the HTML without Paged.js has no DOM hook (pagination
happens at print time): body tokens stay literal there — use \`renderToPdf\` or
Paged.js when the report shows page numbers. \`@page\` margin boxes (running
header/footer, page counter) always resolve.

## Guarantees

- **Pure**: template + data in → HTML/PDF out. No network calls from the engine,
  no telemetry, no persistence — data stays in the client.
- **Format-aware**: refuses \`schemaVersion\` values outside the supported list.
- **Strict**: a construct the engine cannot execute is a structured error with a
  typed code, node id and message; an absent optional value renders the explicit
  empty value with a \`value.missing\` warning. Never a placeholder, never a
  silently blank box (D018).
- **Deterministic**: the same template + data always produce byte-identical PDF.
`;

export async function bundleRuntimeAssets(
  extensionUri: vscode.Uri,
  ir: ProjectIR
): Promise<{
  glue: Uint8Array;
  wasm: Uint8Array;
  pageTokens: Uint8Array;
  pagedjs: Uint8Array;
  versions: string;
  sampleData: unknown;
}> {
  const dist = vscode.Uri.joinPath(extensionUri, "runtime", "dist");
  const glue = await vscode.workspace.fs.readFile(
    vscode.Uri.joinPath(dist, "index.js")
  );
  const wasm = await vscode.workspace.fs.readFile(
    vscode.Uri.joinPath(dist, "rpt-runtime.wasm")
  );
  const pageTokens = await vscode.workspace.fs.readFile(
    vscode.Uri.joinPath(dist, "pageTokens.js")
  );
  let pagedjs: Uint8Array;
  try {
    pagedjs = await vscode.workspace.fs.readFile(
      vscode.Uri.joinPath(dist, "paged.polyfill.js")
    );
  } catch {
    throw new Error(
      "runtime/dist/paged.polyfill.js is missing; run `npm run build:runtime` (D020 / WP37)"
    );
  }
  const runtimeWasm = loadRuntimeWasm(extensionUri);
  return {
    glue: new Uint8Array(glue),
    wasm: new Uint8Array(wasm),
    pageTokens: new Uint8Array(pageTokens),
    pagedjs: new Uint8Array(pagedjs),
    versions: JSON.stringify(
      JSON.parse(runtimeWasm.supported_format_versions())
    ),
    sampleData: JSON.parse(runtimeWasm.sample_data(JSON.stringify(ir))),
  };
}

/** The format versions the shipped runtime accepts (diagnostics toolchain). */
export function supportedFormatVersions(extensionUri: vscode.Uri): string {
  return JSON.stringify(
    JSON.parse(loadRuntimeWasm(extensionUri).supported_format_versions())
  );
}

export interface RuntimeDiagnostic {
  code: string;
  nodeId?: string;
  message: string;
}

export interface RuntimeVerifyResult {
  ok: boolean;
  pages: number;
  pdfBytes: number;
  htmlBytes: number;
  warnings: RuntimeDiagnostic[];
  errors: RuntimeDiagnostic[];
}

/** The `/Type /Page` objects of the byte-direct PDF (never `/Pages`). */
export function countPdfPages(bytes: Uint8Array): number {
  const text = Buffer.from(bytes).toString("latin1");
  return (text.match(/\/Type\s*\/Page\b/g) ?? []).length;
}

/**
 * D020 / WP37: renders the bundled template through the host wasm — HTML and
 * byte-direct PDF — and reports the structured result. A broken template is a
 * structured failure (errors), never a crash.
 */
export function verifyRuntimeTemplate(
  extensionUri: vscode.Uri,
  templateText: string,
  data: unknown,
  options: { assets?: Record<string, string> } = {}
): RuntimeVerifyResult {
  const runtime = loadRuntimeWasm(extensionUri);
  const optionsJson = JSON.stringify({ assets: options.assets ?? {} });
  const html = JSON.parse(
    runtime.render_to_html(templateText, JSON.stringify(data), optionsJson)
  ) as {
    ok: boolean;
    html: string;
    warnings: RuntimeDiagnostic[];
    errors: RuntimeDiagnostic[];
  };
  const pdf = runtime.render_to_pdf(templateText, JSON.stringify(data), optionsJson);
  const pdfWarnings = JSON.parse(pdf.warnings) as RuntimeDiagnostic[];
  const pdfErrors = JSON.parse(pdf.errors) as RuntimeDiagnostic[];
  return {
    ok: html.ok && pdf.ok,
    pages: countPdfPages(pdf.bytes),
    pdfBytes: pdf.bytes.length,
    htmlBytes: html.html.length,
    warnings: [...html.warnings, ...pdfWarnings],
    errors: [...html.errors, ...pdfErrors],
  };
}

export interface RuntimeBundleWriteInput {
  ir: ProjectIR;
  assets: Awaited<ReturnType<typeof bundleRuntimeAssets>>;
  /** The reportset's external image bytes (`path -> base64`), written to assets.json. */
  reportsetAssets?: Record<string, string>;
  sampleData: unknown;
  templateText: string;
  sealed: Uint8Array;
  /** `./paged.polyfill.js` by default; the explicit CDN opt-out otherwise. */
  pagedjsUrl?: string;
}

/**
 * Writes the eight runtime bundle files into `outDir` (D020 / WP37/38): the
 * wasm, its glue, pageTokens, the local Paged.js, the template + sealed
 * alternative, the sample and the README. Shared by `bundleRuntime` and
 * `buildAll`.
 */
export async function writeRuntimeBundle(
  outDir: vscode.Uri,
  input: RuntimeBundleWriteInput
): Promise<number> {
  const pagedjsUrl = input.pagedjsUrl ?? "./paged.polyfill.js";
  await vscode.workspace.fs.createDirectory(outDir);
  const files: Array<[string, Uint8Array]> = [
    ["rpt-runtime.js", input.assets.glue],
    ["rpt-runtime.wasm", input.assets.wasm],
    ["pageTokens.js", input.assets.pageTokens],
    ["paged.polyfill.js", input.assets.pagedjs],
    ["template.rpts", Buffer.from(input.templateText, "utf8")],
    ["template.rptz", input.sealed],
    [
      "assets.json",
      Buffer.from(
        `${JSON.stringify(input.reportsetAssets ?? {}, null, 2)}\n`,
        "utf8"
      ),
    ],
    [
      "index.html",
      Buffer.from(
        SAMPLE_HTML(input.ir, input.sampleData, pagedjsUrl),
        "utf8"
      ),
    ],
    ["README.md", Buffer.from(SAMPLE_README(input.assets.versions), "utf8")],
  ];
  for (const [name, bytes] of files) {
    await vscode.workspace.fs.writeFile(vscode.Uri.joinPath(outDir, name), bytes);
  }
  return files.length;
}

/** The byte-direct PDF of a template through the host wasm (build-all PDFs). */
export function renderRuntimePdf(
  extensionUri: vscode.Uri,
  templateText: string,
  data: unknown
): {
  ok: boolean;
  bytes: Uint8Array;
  warnings: RuntimeDiagnostic[];
  errors: RuntimeDiagnostic[];
} {
  const pdf = loadRuntimeWasm(extensionUri).render_to_pdf(
    templateText,
    JSON.stringify(data),
    "{}"
  );
  return {
    ok: pdf.ok,
    bytes: pdf.bytes,
    warnings: JSON.parse(pdf.warnings) as RuntimeDiagnostic[],
    errors: JSON.parse(pdf.errors) as RuntimeDiagnostic[],
  };
}

export interface RuntimeSealed {
  manifest: string;
  /** The sealed container's `path -> base64` assets, ready for RenderOptions. */
  assets: Record<string, string>;
  sampleData?: unknown;
}

/**
 * D020 / WP42: decodes `template.rptz` through the host wasm (the codec is the
 * same one the runtime uses) so `verifyRuntimeBundle` can check that the sealed
 * alternative carries the same manifest as `template.rpts`.
 */
export function readRuntimeSealed(
  extensionUri: vscode.Uri,
  bytes: Uint8Array
): RuntimeSealed {
  const loaded = JSON.parse(
    loadRuntimeWasm(extensionUri).load_bytes(bytes)
  ) as {
    manifest: string;
    assets?: Record<string, string>;
    sampleData?: unknown;
  };
  return {
    manifest: loaded.manifest,
    assets: loaded.assets ?? {},
    sampleData: loaded.sampleData,
  };
}

export { PAGEDJS_CDN, SAMPLE_HTML, SAMPLE_README };