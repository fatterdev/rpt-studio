import * as vscode from "vscode";
import { ProjectIR, blankIr } from "./ir";
import { DesignerPanel } from "./designerPanel";
import { loadIr, workspaceRoot } from "./irStore";
import { renderToPdf, sampleData, validateReport } from "./coreWasm";
import { uiLocale, uiText } from "./locale";
import { tHost } from "./hostCopy";
import { showRecoveryError, showWarning } from "./hostErrors";
import {
  actionOpenFile,
  actionReveal,
  displayPath,
  pdfErrorText,
  pdfSavedText,
} from "./userCopy";
import { redactSecrets } from "./redaction";
import { logEvent } from "./hostLog";
import { parsePreviewMessage } from "./webviewMessages";
import { PreviewLogEntry, previewLogCopy } from "./previewLog";
import { panelHtml } from "./webviewHtml";

const VIEW_TYPE = "rptStudio.preview";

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
  private lastLog: PreviewLogEntry[] = [];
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
      void showWarning("previewNoReport");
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
      localResourceRoots: [
        vscode.Uri.joinPath(extensionUri, "webview", "dist"),
        vscode.Uri.joinPath(extensionUri, "runtime", "dist"),
      ],
    });
    this.panel.title = tHost("previewTitleWithName", { name: this.ir.meta.name });
    this.wasmUri = this.panel.webview.asWebviewUri(
      vscode.Uri.joinPath(extensionUri, "runtime", "dist", "rpt-runtime.wasm")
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
      (raw: unknown) => {
        const parsed = parsePreviewMessage(raw);
        if (!parsed.ok) {
          // The preview posts two closed messages; anything else is dropped.
          return;
        }
        if (parsed.value.type === "ready") {
          this.postRender();
          return;
        }
        switch (parsed.value.type) {
          case "savePdf":
            void this.savePdf();
            break;
          case "goToBlock":
            void vscode.commands.executeCommand(
              "rpt-studio.selectBlock",
              parsed.value.id
            );
            DesignerPanel.current?.focus();
            break;
          case "copyDiagnostics":
            void vscode.env.clipboard
              .writeText(redactSecrets(previewLogCopy(this.lastLog)))
              .then(() =>
                vscode.window.showInformationMessage(tHost("previewLogCopied"))
              );
            break;
          case "openOutput":
            DesignerPanel.log?.show(true);
            break;
          case "log": {
            const entries = parsed.value.entries as PreviewLogEntry[];
            this.lastLog = [...this.lastLog, ...entries].slice(-500);
            for (const entry of entries) {
              DesignerPanel.log?.appendLine(
                redactSecrets(previewLogCopy([entry]))
              );
            }
            break;
          }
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
    const loadStarted = Date.now();
    const irText = JSON.stringify(this.ir);
    const loadMs = Date.now() - loadStarted;
    const validateStarted = Date.now();
    let report: ReturnType<typeof validateReport> | undefined;
    try {
      report = validateReport(irText);
    } catch {
      report = undefined;
    }
    const validateMs = Date.now() - validateStarted;
    const resolveStarted = Date.now();
    const sample = this.effectiveSample();
    const resolveMs = Date.now() - resolveStarted;
    const errors = report?.errors.length ?? 0;
    const warnings = report?.warnings.length ?? 0;
    const entries: PreviewLogEntry[] = [
      {
        stage: "load",
        level: "info",
        ms: loadMs,
        message: `${this.ir.meta.name} (${irText.length} bytes)`,
      },
      {
        stage: "validate",
        level: errors > 0 ? "error" : warnings > 0 ? "warning" : "info",
        ms: validateMs,
        message: `${errors} error(s), ${warnings} warning(s)`,
      },
      {
        stage: "resolve",
        level: "info",
        ms: resolveMs,
        message: sample === undefined ? "no sample data" : "sample data resolved",
      },
    ];
    this.lastLog = entries;
    this.post({
      type: "render",
      ir: this.ir,
      assets: this.assets,
      sample,
      wasmUri: this.wasmUri.toString(),
      locale: uiLocale(),
      log: entries,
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
      const startedAt = Date.now();
      const result = renderToPdf(
        JSON.stringify(this.ir),
        JSON.stringify(this.effectiveSample() ?? {}),
        JSON.stringify({ assets: this.assets })
      );
      if (!result.ok) {
        // D018 / CE5: an unsupported construct stops the render; no PDF bytes
        // are written and the structured errors ride the notification.
        logEvent("warn", "runtime.render.failed", () => ({
          format: "pdf",
          reportset: this.ir.meta.name,
          errors: result.errors.length,
          ms: Date.now() - startedAt,
        }));
        const details = redactSecrets(
          result.errors.map((error) => `${error.code}: ${error.message}`).join("; ")
        );
        this.post({ type: "pdfResult", ok: false, message: details });
        const failureEntry: PreviewLogEntry = {
          stage: "pdf",
          level: "error",
          ms: Date.now() - startedAt,
          code: result.errors[0]?.code,
          nodeId: result.errors[0]?.nodeId,
          message: details,
        };
        this.lastLog = [...this.lastLog, failureEntry].slice(-500);
        this.post({ type: "renderLog", entries: [failureEntry] });
        void showRecoveryError(pdfErrorText(details), ["showProblems", "runDiagnostics"]);
        return;
      }
      await vscode.workspace.fs.writeFile(target, result.bytes);
      logEvent("info", "runtime.render", () => ({
        format: "pdf",
        reportset: this.ir.meta.name,
        warnings: result.warnings.length,
        bytes: result.bytes.length,
        ms: Date.now() - startedAt,
      }));
      const pdfEntry: PreviewLogEntry = {
        stage: "pdf",
        level: result.warnings.length > 0 ? "warning" : "info",
        ms: Date.now() - startedAt,
        message: `${result.bytes.length} bytes, ${result.warnings.length} warning(s)`,
      };
      this.lastLog = [...this.lastLog, pdfEntry].slice(-500);
      this.post({ type: "renderLog", entries: [pdfEntry] });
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
      const message = redactSecrets(err instanceof Error ? err.message : String(err));
      logEvent("warn", "runtime.render.failed", () => ({
        format: "pdf",
        reportset: this.ir.meta.name,
        error: message,
      }));
      this.post({ type: "pdfResult", ok: false, message });
      const catchEntry: PreviewLogEntry = {
        stage: "pdf",
        level: "error",
        message,
      };
      this.lastLog = [...this.lastLog, catchEntry].slice(-500);
      this.post({ type: "renderLog", entries: [catchEntry] });
      void showRecoveryError(pdfErrorText(message), ["runDiagnostics"]);
    }
  }

  private post(message: unknown): void {
    void this.panel.webview.postMessage(message);
  }

  private html(webview: vscode.Webview): string {
    const js = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "preview.js"));
    const css = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "preview.css"));
    return panelHtml({
      title: uiText("rpt-studio Preview", "Anteprima rpt-studio"),
      locale: uiLocale(),
      cspSource: webview.cspSource,
      scriptUri: js.toString(),
      styleUri: css.toString(),
      wasm: true,
    });
  }
}
