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

const SAMPLE_HTML = (ir: ProjectIR, data: unknown): string => `<!doctype html>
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
  <script src="https://cdn.jsdelivr.net/npm/pagedjs@0.4.3/dist/paged.polyfill.js"></script>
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

    try {
      const runtime = await createRuntime();
      const result = runtime.renderToHtml(template, data);
      for (const warning of result.warnings) {
        console.warn("[rpt-studio]", warning.code, warning.nodeId, warning.message);
      }
      // Flow body page tokens (docs/FORMAT.md §Page tokens): the stateless
      // handler resolves \`{page}\`/\`{pages}\` against the chunker's cursor.
      window.Paged.registerHandlers(PageTokensHandler);
      const flow = await new window.Paged.Previewer().preview(result.html);
      console.log("[rpt-studio] rendered " + flow.pages.length + " page(s).");

      // v2: byte-direct PDF from the WASM engine — no print pipeline involved.
      document.getElementById("pdfBtn").onclick = () => {
        const pdf = runtime.renderToPdf(template, data);
        for (const warning of pdf.warnings) {
          console.warn("[rpt-studio pdf]", warning.code, warning.nodeId, warning.message);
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
dependency-free page-token module (\`pageTokens.js\`), the template
(\`template.rpts\`) and its sealed alternative (\`template.rptz\`) plus a
runnable sample (\`index.html\`).

Supported format versions: \`${versions}\`.

## Run the sample

The sample needs HTTP (browsers do not fetch WASM over \`file://\`) and fetches
Paged.js from a CDN for the HTML preview:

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
  const data = /* your payload, plain JSON */;
  const runtime = await createRuntime();
  const html = runtime.renderToHtml(template, data);
  console.log(html.warnings); // honest degradation notes — never silent
  document.getElementById("root").innerHTML = html.html;

  // Byte-direct PDF (v2) — returns { bytes: Uint8Array, warnings }.
  const pdf = runtime.renderToPdf(template, data);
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
- **Honest**: unbound fields, repeats without a collection and unknown condition
  operators degrade to visible placeholders + warnings, never silently blank.
- **Deterministic**: the same template + data always produce byte-identical PDF.
`;

export async function bundleRuntimeAssets(
  extensionUri: vscode.Uri,
  ir: ProjectIR
): Promise<{
  glue: Uint8Array;
  wasm: Uint8Array;
  pageTokens: Uint8Array;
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
  const runtimeWasm = loadRuntimeWasm(extensionUri);
  return {
    glue: new Uint8Array(glue),
    wasm: new Uint8Array(wasm),
    pageTokens: new Uint8Array(pageTokens),
    versions: JSON.stringify(
      JSON.parse(runtimeWasm.supported_format_versions())
    ),
    sampleData: JSON.parse(runtimeWasm.sample_data(JSON.stringify(ir))),
  };
}

export { SAMPLE_HTML, SAMPLE_README };