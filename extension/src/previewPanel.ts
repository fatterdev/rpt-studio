import * as vscode from "vscode";
import { ProjectIR, blankIr } from "./ir";
import { DesignerPanel } from "./designerPanel";
import { loadIr, workspaceRoot } from "./irStore";
import { renderToPdf, sampleData } from "./coreWasm";
import { uiLocale, uiText } from "./locale";
import { tHost } from "./hostCopy";
import {
  actionOpenFile,
  actionReveal,
  displayPath,
  pdfErrorText,
  pdfSavedText,
} from "./userCopy";

const VIEW_TYPE = "rptStudio.preview";

interface PreviewMessage {
  type: "ready" | "savePdf";
}

// The preview is the print surface (D017 / WP31): Paged.js renders the real
// pages from the sample data, the toolbar prints them or writes the byte-direct
// PDF through the same runtime engine (`renderToPdf`). Live updates keep it in
// sync with the designer.
export class PreviewPanel {
  public static current: PreviewPanel | undefined;

  private readonly panel: vscode.WebviewPanel;
  private readonly wasmUri: vscode.Uri;
  private ir: ProjectIR;
  private assets: Record<string, string>;
  private sample: unknown;
  private renderTimer: ReturnType<typeof setTimeout> | undefined;
  private disposed = false;

  public static async show(
    extensionUri: vscode.Uri,
    ir?: ProjectIR,
    assets: Record<string, string> = {},
    sample?: unknown
  ): Promise<void> {
    if (!ir) {
      if (DesignerPanel.current) {
        ir = await DesignerPanel.current.latestIr();
        assets = DesignerPanel.current.assetsMap();
        sample = DesignerPanel.current.sampleDataValue();
      }
      if (!ir) {
        ir = await loadIr();
      }
    }
    if (!ir) {
      void vscode.window.showWarningMessage(tHost("previewNoReport"));
      ir = blankIr();
    }
    if (PreviewPanel.current) {
      PreviewPanel.current.reveal(ir, assets, sample);
      return;
    }
    new PreviewPanel(extensionUri, ir, assets, sample);
  }

  private constructor(
    private readonly extensionUri: vscode.Uri,
    ir: ProjectIR,
    assets: Record<string, string>,
    sample?: unknown
  ) {
    this.ir = ir;
    this.assets = assets;
    this.sample = sample;
    this.panel = vscode.window.createWebviewPanel(VIEW_TYPE, tHost("previewTitle"), vscode.ViewColumn.Beside, {
      enableScripts: true,
      retainContextWhenHidden: true,
      localResourceRoots: [vscode.Uri.joinPath(extensionUri, "webview", "dist")],
    });
    this.panel.title = tHost("previewTitleWithName", { name: this.ir.meta.name });
    this.wasmUri = this.panel.webview.asWebviewUri(
      vscode.Uri.joinPath(extensionUri, "webview", "dist", "runtime-wasm.wasm")
    );
    this.panel.webview.html = this.html(this.panel.webview);
    this.panel.onDidDispose(
      () => {
        this.disposed = true;
        if (this.renderTimer) {
          clearTimeout(this.renderTimer);
          this.renderTimer = undefined;
        }
        PreviewPanel.current = undefined;
      },
      null,
      []
    );
    this.panel.webview.onDidReceiveMessage(
      (msg: PreviewMessage) => {
        if (msg.type === "ready") {
          this.postRender();
        } else if (msg.type === "savePdf") {
          void this.savePdf();
        }
      },
      null,
      []
    );
    PreviewPanel.current = this;
  }

  private reveal(ir: ProjectIR, assets: Record<string, string>, sample?: unknown): void {
    this.update(ir, assets, sample);
    this.panel.reveal();
  }

  /** Live preview (WP24 / D017): the designer pushes every IR change; the
   * re-render is debounced so a drag/prop burst does not re-chunk per keystroke. */
  public update(ir: ProjectIR, assets: Record<string, string>, sample?: unknown): void {
    this.ir = ir;
    this.assets = assets;
    this.sample = sample;
    if (this.disposed) {
      return;
    }
    this.panel.title = tHost("previewTitleWithName", { name: this.ir.meta.name });
    if (this.renderTimer) {
      clearTimeout(this.renderTimer);
    }
    this.renderTimer = setTimeout(() => {
      this.renderTimer = undefined;
      if (this.disposed) {
        return;
      }
      this.postRender();
    }, 250);
  }

  /** The preview always has data: the container's sample data when present,
   * otherwise the deterministic sample contract the exporters use. */
  private effectiveSample(): unknown {
    if (this.sample !== undefined) {
      return this.sample;
    }
    try {
      return sampleData(JSON.stringify(this.ir));
    } catch {
      return undefined;
    }
  }

  private postRender(): void {
    this.post({
      type: "render",
      ir: this.ir,
      assets: this.assets,
      sample: this.effectiveSample(),
      wasmUri: this.wasmUri.toString(),
      locale: uiLocale(),
    });
  }

  private async savePdf(): Promise<void> {
    const root = workspaceRoot();
    const stem =
      (this.ir.meta.name || "report")
        .replace(/[^\w.-]+/g, "-")
        .replace(/^-+|-+$/g, "") || "report";
    const defaultUri = root ? vscode.Uri.joinPath(root, `${stem}.pdf`) : undefined;
    const target = await vscode.window.showSaveDialog({
      filters: { PDF: ["pdf"] },
      saveLabel: tHost("previewSavePdf"),
      defaultUri,
    });
    if (!target) {
      this.post({ type: "pdfResult", ok: false, cancelled: true });
      return;
    }
    try {
      const result = renderToPdf(
        JSON.stringify(this.ir),
        JSON.stringify(this.effectiveSample() ?? {}),
        JSON.stringify({ assets: this.assets })
      );
      await vscode.workspace.fs.writeFile(target, result.bytes);
      const rootPath = root?.fsPath;
      this.post({
        type: "pdfResult",
        ok: true,
        path: displayPath(target.fsPath, rootPath),
        warnings: result.warnings.length,
      });
      const open = actionOpenFile();
      const reveal = actionReveal();
      const choice = await vscode.window.showInformationMessage(
        pdfSavedText(target.fsPath, rootPath),
        open,
        reveal
      );
      if (choice === open) {
        await vscode.env.openExternal(target);
      } else if (choice === reveal) {
        await vscode.commands.executeCommand("revealFileInOS", target);
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      this.post({ type: "pdfResult", ok: false, message });
      void vscode.window.showErrorMessage(pdfErrorText(message));
    }
  }

  private post(message: unknown): void {
    void this.panel.webview.postMessage(message);
  }

  private html(webview: vscode.Webview): string {
    const js = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "preview.js"));
    const css = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "preview.css"));
    const csp = webview.cspSource;
    return `<!DOCTYPE html>
<html lang="${uiLocale()}">
<head>
  <meta charset="UTF-8">
  <title>${uiText("rpt-studio Preview", "Anteprima rpt-studio")}</title>
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${csp} data:; style-src ${csp} 'unsafe-inline'; script-src ${csp} 'wasm-unsafe-eval'; font-src ${csp} data:;">
  <link rel="stylesheet" href="${css}">
</head>
<body>
  <div id="root"></div>
  <script src="${js}"></script>
</body>
</html>`;
  }
}
