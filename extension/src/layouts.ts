// Sidebar layout presets (W6). Pure and `vscode`-free: the host persists the
// chosen preset and writes the context keys, package.json pins the matching
// `when` clauses, and test-layouts.mjs verifies both against this module.
//
// The preset only hides views; it never removes them from the contribution
// surface, so VS Code's own view customization still applies and the `All`
// preset makes every view reachable again.
import type { HostCopyKey } from "./hostCopy";

export const LAYOUT_PRESETS = ["author", "import", "data", "all"] as const;
export type LayoutId = (typeof LAYOUT_PRESETS)[number];

export const DEFAULT_LAYOUT: LayoutId = "author";

/** workspaceState key holding the persisted preset. */
export const LAYOUT_STATE_KEY = "rptStudio.layout";

/** Context keys the host keeps in sync with the workbench. */
export const LAYOUT_CONTEXT_KEYS = {
  layout: "rptStudio.layout",
  hasWorkingReportset: "rptStudio.hasWorkingReportset",
  hasModel: "rptStudio.hasModel",
  hasSelection: "rptStudio.hasSelection",
  hasLosses: "rptStudio.hasLosses",
} as const;

export interface LayoutContext {
  layout: LayoutId;
  hasWorkingReportset: boolean;
  hasModel: boolean;
  hasSelection: boolean;
  hasLosses: boolean;
}

export interface LayoutPresetCopy {
  id: LayoutId;
  labelKey: HostCopyKey;
  descriptionKey: HostCopyKey;
}

/** QuickPick order and copy keys for the layout presets. */
export const LAYOUT_PRESET_COPY: readonly LayoutPresetCopy[] = [
  {
    id: "author",
    labelKey: "layoutAuthorLabel",
    descriptionKey: "layoutAuthorDescription",
  },
  {
    id: "import",
    labelKey: "layoutImportLabel",
    descriptionKey: "layoutImportDescription",
  },
  {
    id: "data",
    labelKey: "layoutDataLabel",
    descriptionKey: "layoutDataDescription",
  },
  {
    id: "all",
    labelKey: "layoutAllLabel",
    descriptionKey: "layoutAllDescription",
  },
];

/** Normalizes an unknown persisted value to a known preset (default Author). */
export function normalizeLayout(value: unknown): LayoutId {
  return typeof value === "string" &&
    (LAYOUT_PRESETS as readonly string[]).includes(value)
    ? (value as LayoutId)
    : DEFAULT_LAYOUT;
}

/** The context key/value pairs the host writes through `setContext`. */
export function layoutContextValues(
  context: LayoutContext
): Record<string, string | boolean> {
  return {
    [LAYOUT_CONTEXT_KEYS.layout]: context.layout,
    [LAYOUT_CONTEXT_KEYS.hasWorkingReportset]: context.hasWorkingReportset,
    [LAYOUT_CONTEXT_KEYS.hasModel]: context.hasModel,
    [LAYOUT_CONTEXT_KEYS.hasSelection]: context.hasSelection,
    [LAYOUT_CONTEXT_KEYS.hasLosses]: context.hasLosses,
  };
}

export const VIEW_IDS = {
  reportsets: "rptStudio.reportsets",
  toolbox: "rptStudio.toolbox",
  outline: "rptStudio.outline",
  refs: "rptStudio.refs",
  formulas: "rptStudio.formulas",
  dataModel: "rptStudio.dataModel",
  props: "rptStudio.props",
  losses: "rptStudio.losses",
  problems: "rptStudio.problems",
  actions: "rptStudio.actions",
  batchRuns: "rptStudio.batchRuns",
} as const;

export type ViewKey = keyof typeof VIEW_IDS;

/**
 * Canonical `when` clauses for the sidebar views. `undefined` means the view
 * is always shown (Reportsets). `All` opens every layout gate; context keys
 * still decide the contextual views in the focused presets.
 */
export const VIEW_WHEN_CLAUSES: Record<ViewKey, string | undefined> = {
  reportsets: undefined,
  toolbox: "rptStudio.layout == author || rptStudio.layout == all",
  outline:
    "rptStudio.layout == author || rptStudio.layout == all || rptStudio.hasWorkingReportset",
  refs: "rptStudio.layout == all || ((rptStudio.layout == author || rptStudio.layout == data) && rptStudio.hasWorkingReportset)",
  formulas: "rptStudio.layout == all || ((rptStudio.layout == author || rptStudio.layout == data) && rptStudio.hasWorkingReportset)",
  dataModel:
    "rptStudio.layout == all || rptStudio.layout == data || (rptStudio.layout == author && rptStudio.hasModel)",
  props: "rptStudio.layout == all || (rptStudio.layout == author && rptStudio.hasSelection)",
  losses:
    "rptStudio.layout == all || rptStudio.layout == import || rptStudio.hasLosses",
  problems: "rptStudio.layout == all || rptStudio.layout == import",
  actions: "rptStudio.layout == all || rptStudio.layout == import",
  batchRuns: "rptStudio.layout == all || rptStudio.layout == import",
};

/** Pure mirror of the manifest `when` clauses (used by the layout test). */
export function isViewVisible(view: ViewKey, context: LayoutContext): boolean {
  switch (view) {
    case "reportsets":
      return true;
    case "toolbox":
      return context.layout === "author" || context.layout === "all";
    case "outline":
      return (
        context.layout === "author" ||
        context.layout === "all" ||
        context.hasWorkingReportset
      );
    case "refs":
    case "formulas":
      return (
        context.layout === "all" ||
        ((context.layout === "author" || context.layout === "data") &&
          context.hasWorkingReportset)
      );
    case "dataModel":
      return (
        context.layout === "all" ||
        context.layout === "data" ||
        (context.layout === "author" && context.hasModel)
      );
    case "props":
      return (
        context.layout === "all" ||
        (context.layout === "author" && context.hasSelection)
      );
    case "losses":
      return (
        context.layout === "all" ||
        context.layout === "import" ||
        context.hasLosses
      );
    case "problems":
    case "actions":
    case "batchRuns":
      return context.layout === "all" || context.layout === "import";
  }
}

/** All visible views for a context, in contribution order. */
export function visibleViews(context: LayoutContext): ViewKey[] {
  return (Object.keys(VIEW_IDS) as ViewKey[]).filter((view) =>
    isViewVisible(view, context)
  );
}
