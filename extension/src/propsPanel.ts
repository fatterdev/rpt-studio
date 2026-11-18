import * as vscode from "vscode";
import { DesignerPanel, HostCommand, SelectionInfo } from "./designerPanel";
import { uiLocale, uiText } from "./locale";

const VIEW_TYPE = "rptStudio.props";

interface PropsMessage {
  type: "ready" | "applyProps" | "focus";
  id?: string;
  props?: Record<string, unknown>;
}

// WebviewView in the rpt-studio sidebar (activity bar): edits the props of the
// block selected in the canvas. Selection arrives from DesignerPanel; edits
// flow back through DesignerPanel.forward() so the canvas stays the single
// mutator of design state.
export class PropsPanel implements vscode.WebviewViewProvider {
  public static current: PropsPanel | undefined;

  private view: vscode.WebviewView | undefined;
  private pending: SelectionInfo | null = null;

  constructor(private readonly extensionUri: vscode.Uri) {}

  public resolveWebviewView(view: vscode.WebviewView): void {
    this.view = view;
    PropsPanel.current = this;
    view.webview.options = {
      enableScripts: true,
      localResourceRoots: [vscode.Uri.joinPath(this.extensionUri, "webview", "dist")],
    };
    view.webview.html = this.html(view.webview);
    view.webview.onDidReceiveMessage(
      (msg: PropsMessage) => {
        if (msg.type === "ready") {
          this.push(this.pending);
        } else if (msg.type === "applyProps" && msg.id && msg.props) {
          DesignerPanel.current?.forward({ type: "applyProps", id: msg.id, props: msg.props });
        }
      },
      null,
      []
    );
    view.onDidDispose(
      () => {
        if (PropsPanel.current === this) {
          PropsPanel.current = undefined;
        }
        this.view = undefined;
      },
      null,
      []
    );
    this.push(this.pending);
  }

  public showSelection(selection: SelectionInfo | null): void {
    this.pending = selection;
    this.push(selection);
  }

  /** Enter-in-canvas gesture (WP24): reveal the Props view and focus its first
   * editable field. Returns false when the view was never resolved, so the
   * caller can reveal the container instead. */
  public focusFirstField(): boolean {
    if (!this.view) {
      return false;
    }
    this.view.show(false);
    void this.view.webview.postMessage({ type: "focus" });
    return true;
  }

  private push(selection: SelectionInfo | null): void {
    if (!this.view) {
      return;
    }
    void this.view.webview.postMessage(
      selection
        ? { type: "selection", locale: uiLocale(), ...selection }
        : { type: "selection", id: null, locale: uiLocale() }
    );
  }

  private html(webview: vscode.Webview): string {
    const js = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "props.js"));
    const css = webview.asWebviewUri(vscode.Uri.joinPath(this.extensionUri, "webview", "dist", "props.css"));
    const csp = webview.cspSource;
    return `<!DOCTYPE html>
<html lang="${uiLocale()}">
<head>
  <meta charset="UTF-8">
  <title>${uiText("rpt-studio Props", "Proprietà rpt-studio")}</title>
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