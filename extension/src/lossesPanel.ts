import * as vscode from "vscode";
import { DesignerPanel } from "./designerPanel";
import { ProjectIR } from "./ir";
import { LossPatch } from "./lossLedger";
import { uiLocale, uiText } from "./locale";

const VIEW_TYPE = "rptStudio.losses";

interface LossesMessage {
  type: "ready" | "jump" | "resolve";
  id?: string;
  occurrenceId?: string;
  patch?: unknown;
}

// WebviewView in the rpt-studio sidebar (activity bar): the loss ledger of the
// open IR (D014 / WP12). Filters and jump are read-only; a resolve patch flows
// back through DesignerPanel so the host stays the single IR mutator.
export class LossesPanel implements vscode.WebviewViewProvider {
  public static current: LossesPanel | undefined;

  private view: vscode.WebviewView | undefined;
  private pending: ProjectIR | null = null;

  constructor(private readonly extensionUri: vscode.Uri) {}

  public resolveWebviewView(view: vscode.WebviewView): void {
    this.view = view;
    LossesPanel.current = this;
    view.webview.options = {
      enableScripts: true,
      localResourceRoots: [vscode.Uri.joinPath(this.extensionUri, "webview", "dist")],
    };
    view.webview.html = this.html(view.webview);
    view.webview.onDidReceiveMessage(
      (msg: LossesMessage) => {
        switch (msg.type) {
          case "ready":
            this.push();
            break;
          case "jump":
            if (msg.id) {
              DesignerPanel.current?.revealIfHidden();
              DesignerPanel.current?.forward({ type: "selectBlock", id: msg.id });
            }
            break;
          case "resolve":
            if (msg.occurrenceId && msg.patch !== undefined) {
              if (!DesignerPanel.current) {
                this.showResolveResult(false, "Open the designer first.");
                break;
              }
              const result = DesignerPanel.current.resolveLoss(
                msg.occurrenceId,
                msg.patch as LossPatch
              );
              this.showResolveResult(result.ok, result.reason);
            }
            break;
        }
      },
      null,
      []
    );
    view.onDidDispose(
      () => {
        if (LossesPanel.current === this) {
          LossesPanel.current = undefined;
        }
        this.view = undefined;
      },
      null,
      []
    );
    this.push();
  }

  /** The open designer's IR (null when the designer is closed). */
  public showIr(ir: ProjectIR | null): void {
    this.pending = ir;
    this.push();
  }

  public showResolveResult(ok: boolean, error?: string): void {
    void this.view?.webview.postMessage({ type: "resolveResult", ok, error });
  }

  private push(): void {
    if (!this.view) {
      return;
    }
    // v2: the document carries no asset registry — image data URIs stay in the
    // node sources (the panel only reads the ledger, never the bytes).
    void this.view.webview.postMessage({
      type: "losses",
      ir: this.pending,
      locale: uiLocale(),
    });
  }

  private html(webview: vscode.Webview): string {
    const js = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "losses.js"));
    const css = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "losses.css"));
    const csp = webview.cspSource;
    return `<!DOCTYPE html>
<html lang="${uiLocale()}">
<head>
  <meta charset="UTF-8">
  <title>${uiText("rpt-studio Losses", "Perdite rpt-studio")}</title>
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${csp} data:; style-src ${csp} 'unsafe-inline'; script-src ${csp}; font-src ${csp} data:;">
  <link rel="stylesheet" href="${css}">
</head>
<body>
  <div id="root"></div>
  <script src="${js}"></script>
</body>
</html>`;
  }
}
