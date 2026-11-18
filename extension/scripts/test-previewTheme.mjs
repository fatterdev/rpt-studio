// WP24 / D017: the preview tab is a webview surface, so its chrome must follow
// the workbench theme. Pins the theme contract and blocks the hardcoded light
// palette from coming back (the paper stays white — it is paper).
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const css = fs.readFileSync(
  path.join(extRoot, "webview", "src", "preview", "styles.css"),
  "utf8"
);

let failed = 0;
function check(name, condition) {
  if (condition) {
    console.log(`ok ${name}`);
  } else {
    failed++;
    console.error(`FAIL ${name}`);
  }
}

check("body background follows the theme", css.includes("var(--vscode-editor-background"));
check("body foreground follows the theme", css.includes("var(--vscode-editor-foreground"));
check("status text follows the theme", css.includes("var(--vscode-descriptionForeground"));
check("page shadow follows the theme", css.includes("var(--vscode-widget-shadow"));
check("no hardcoded slate background", !css.includes("background: #e2e8f0"));
check("paper stays white", /\.pagedjs_page\s*\{[^}]*background:\s*white/.test(css));

// WP31: the preview is the print surface. The toolbar follows the theme, the
// print stylesheet hides the chrome, and forced colors keep the actions usable.
const main = fs.readFileSync(
  path.join(extRoot, "webview", "src", "preview", "main.ts"),
  "utf8"
);
check("toolbar follows the theme", css.includes(".rs-print-toolbar") && css.includes("var(--vscode-editorWidget-background"));
check("toolbar buttons follow the theme", css.includes("var(--vscode-button-background"));
check("print hides the toolbar and status", /@media print[\s\S]*\.rs-print-toolbar[\s\S]*display:\s*none/.test(css));
check("print removes the page shadow", /@media print[\s\S]*box-shadow:\s*none/.test(css));
check("forced colors cover the toolbar", /@media \(forced-colors: active\)[\s\S]*\.rs-toolbar-btn/.test(css));
check("preview posts savePdf to the host", main.includes('vscode.postMessage({ type: "savePdf" })'));
check("preview calls the print dialog", main.includes("window.print()"));
check("preview renders sample data when present", main.includes('mode: sample === undefined ? "design" : "data"'));
check("preview has page navigation", main.includes("previousPage") && main.includes("nextPage"));

console.log(failed === 0 ? "\nPREVIEW THEME GREEN" : `\nPREVIEW THEME: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
