import * as vscode from "vscode";
import { BLOCK_ORDER, BLOCKS, BlockType } from "../blocks";
import { resolveLocale } from "../i18n";
import { uiLocale } from "../locale";
import { tBlockDetail, tBlockLabel, tSidebar } from "./sidebarCopy";

// Static block catalog mirroring the designer's shared block config (src/blocks.ts).
// Click inserts the block into the working reportset via rpt-studio.insertBlock.
export class ToolboxTreeProvider implements vscode.TreeDataProvider<BlockType> {
  readonly onDidChangeTreeData: vscode.Event<BlockType | undefined | void> | undefined =
    undefined;

  public getTreeItem(block: BlockType): vscode.TreeItem {
    const blockLocale = resolveLocale(uiLocale());
    const label = tBlockLabel(block, blockLocale);
    const item = new vscode.TreeItem(label);
    item.iconPath = new vscode.ThemeIcon(BLOCKS[block].icon);
    item.tooltip = new vscode.MarkdownString(
      `**${label}**\n\n${tBlockDetail(block, blockLocale)}\n\n${tSidebar("clickToInsert")}`
    );
    item.command = {
      command: "rpt-studio.insertBlock",
      title: tSidebar("insertBlockTitle", { label }),
      arguments: [block],
    };
    item.contextValue = "toolboxBlock";
    return item;
  }

  public getChildren(): BlockType[] {
    return BLOCK_ORDER;
  }
}
