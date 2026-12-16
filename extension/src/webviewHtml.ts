// The one webview shell (PR8): every panel gets the same strict CSP, the same
// no-inline-script markup and the same escaping. Pure and `vscode`-free so
// `scripts/test-webviewSecurity.mjs` can build the exact panel HTML without an
// editor host.
//
// CSP rules:
// - `default-src 'none'` — nothing is allowed unless a directive says so.
// - scripts only from the webview resource origin; no `'unsafe-eval'`, no
//   `'unsafe-inline'`, no remote host, no `data:` script.
// - `'wasm-unsafe-eval'` only on the wasm hosts (designer, preview): the
//   runtime engine instantiates its local `.wasm` asset. The sidebar panels
//   (losses, props) never load wasm and never get the allowance.
// - styles are local plus `'unsafe-inline'` (React/Paged.js set element
//   styles); images and fonts are local plus `data:`.

export interface PanelShell {
  title: string;
  locale: string;
  /** `webview.cspSource` — the only allowed resource origin. */
  cspSource: string;
  scriptUri: string;
  styleUri: string;
  /** True only for the panels that instantiate the wasm runtime. */
  wasm: boolean;
}

function escapeAttribute(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

/** The strict CSP of one panel (exported for the security test). */
export function panelCsp(cspSource: string, wasm: boolean): string {
  const script = wasm ? `${cspSource} 'wasm-unsafe-eval'` : cspSource;
  return [
    "default-src 'none'",
    // Explicit even though `default-src 'none'` already covers it: the webview
    // never opens a network connection (Paged.js carries an XHR code path, the
    // CSP is what makes it unreachable).
    "connect-src 'none'",
    "object-src 'none'",
    `img-src ${cspSource} data:`,
    `style-src ${cspSource} 'unsafe-inline'`,
    `script-src ${script}`,
    `font-src ${cspSource} data:`,
  ].join("; ");
}

/** The full panel document: meta CSP, one local stylesheet, one local script. */
export function panelHtml(shell: PanelShell): string {
  const csp = escapeAttribute(panelCsp(shell.cspSource, shell.wasm));
  return `<!DOCTYPE html>
<html lang="${escapeAttribute(shell.locale)}">
<head>
  <meta charset="UTF-8">
  <title>${escapeAttribute(shell.title)}</title>
  <meta http-equiv="Content-Security-Policy" content="${csp}">
  <link rel="stylesheet" href="${escapeAttribute(shell.styleUri)}">
</head>
<body>
  <div id="root"></div>
  <script src="${escapeAttribute(shell.scriptUri)}"></script>
</body>
</html>`;
}
