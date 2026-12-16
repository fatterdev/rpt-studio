import * as vscode from "vscode";
import { DesignerPanel, HostCommand, SelectionInfo } from "./designerPanel";
import { uiLocale, uiText } from "./locale";
import { parsePropsMessage } from "./webviewMessages";
import { panelHtml } from "./webviewHtml";

const VIEW_TYPE = "rptStudio.props";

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
      (raw: unknown) => {
        const parsed = parsePropsMessage(raw);
        if (!parsed.ok) {
          return;
        }
        const msg = parsed.value;
        if (msg.type === "ready") {
          this.push(this.pending);
        } else if (msg.type === "applyProps") {
          DesignerPanel.current?.forward({
            type: "applyProps",
            id: msg.id,
            props: msg.props,
          });
        } else if (msg.type === "assetCommand") {
          // D020 / WP33: the asset picker routes through the same host
          // commands as the palette, so the canvas stays the single IR mutator.
          const command =
            msg.command === "add"
              ? "rpt-studio.addImageAsset"
              : msg.command === "replace"
                ? "rpt-studio.replaceImageAsset"
                : msg.command === "reveal"
                  ? "rpt-studio.revealImageAsset"
                  : "rpt-studio.deleteImageAsset";
          void vscode.commands.executeCommand(command, {
            id: msg.id,
            source: msg.source,
          });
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
    return panelHtml({
      title: uiText("rpt-studio Props", "Proprietà rpt-studio"),
      locale: uiLocale(),
      cspSource: webview.cspSource,
      scriptUri: js.toString(),
      styleUri: css.toString(),
      wasm: false,
    });
  }
}