// Host-side ledger projection (D014 / WP12): the deterministic markdown is
// rendered from `losses[]` + `decisions[]` and written beside the `.rpts`.
// The markdown renderer and the sha256 hasher are shared with the MCP server
// (`lossLedger.ts` / `reportsetCore.ts`); this module is only the vscode
// write adapter.
import * as vscode from "vscode";
import { ProjectIR } from "./ir";
import { sha256OfBase64 } from "./reportsetCore";
import { LOSS_LEDGER_FILENAME, renderLossLedger } from "./lossLedger";

export { sha256OfBase64 };

export function renderLossLedgerForIr(ir: ProjectIR): string {
  return renderLossLedger(ir, sha256OfBase64);
}

export async function writeLossLedgerTo(dir: vscode.Uri, ir: ProjectIR): Promise<void> {
  await vscode.workspace.fs.createDirectory(dir);
  await vscode.workspace.fs.writeFile(
    vscode.Uri.joinPath(dir, LOSS_LEDGER_FILENAME),
    Buffer.from(renderLossLedgerForIr(ir), "utf8")
  );
}
