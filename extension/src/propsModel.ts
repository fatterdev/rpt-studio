// Props information architecture and unit handling (D017 / WP30). Pure and
// vscode-free: the host filters the field catalog by layout, the Props webview
// groups the visible fields into sections and converts millimetre values to the
// user's editor unit. Tests cover both halves without a VS Code host.
import {
  BLOCKS,
  BlockFieldDef,
  BlockType,
  FRAME_FIELDS,
  GRID_FIELDS,
  PAGE_BLOCK,
  PROPS_SECTIONS,
  PropsSection,
} from "./blocks";
import { ProjectIR } from "./ir";

export type PropsLayout = "flow" | "positioned";

export interface FieldVisibility {
  layout: PropsLayout;
  /** The page declares a grid (only then grid.col/grid.span make sense). */
  hasGrid: boolean;
}

/** Drops positioned-only fields on flow documents (v2 invariant 11). */
export function filterFields(
  fields: Record<string, BlockFieldDef>,
  visibility: FieldVisibility
): Record<string, BlockFieldDef> {
  const out: Record<string, BlockFieldDef> = {};
  for (const [name, field] of Object.entries(fields)) {
    if (field.layout === "positioned" && visibility.layout !== "positioned") {
      continue;
    }
    out[name] = field;
  }
  return out;
}

/** The visible field catalog of one block type for the current layout. */
export function fieldsForBlock(
  type: BlockType | undefined,
  visibility: FieldVisibility
): Record<string, BlockFieldDef> {
  if (!type || !BLOCKS[type]) {
    return {};
  }
  const base = filterFields(BLOCKS[type].fields, visibility);
  if (visibility.layout !== "positioned") {
    return base;
  }
  return {
    ...base,
    ...FRAME_FIELDS,
    ...(visibility.hasGrid ? GRID_FIELDS : {}),
  };
}

/** The visible page-model fields (root pseudo-block). */
export function pageFields(visibility: FieldVisibility): Record<string, BlockFieldDef> {
  return filterFields(PAGE_BLOCK.fields, visibility);
}

/** The current document's visibility profile. */
export function visibilityFor(ir: ProjectIR): FieldVisibility {
  return {
    layout: ir.layout === "positioned" ? "positioned" : "flow",
    hasGrid: !!ir.pageSetup.grid,
  };
}

export interface PropsGroup {
  id: PropsSection;
  label: string;
  fields: [string, BlockFieldDef][];
}

/** Groups the visible fields into the fixed section order; empty sections are
 * omitted (a Field block never shows an empty Content header). `labelFor`
 * localizes the section titles; the default keeps the English catalog. */
export function groupProps(
  fields: Record<string, BlockFieldDef>,
  labelFor: (section: PropsSection) => string = (section) =>
    PROPS_SECTIONS.find((entry) => entry.id === section)?.label ?? section
): PropsGroup[] {
  const buckets = new Map<PropsSection, [string, BlockFieldDef][]>();
  for (const entry of Object.entries(fields)) {
    const section = entry[1].section ?? "advanced";
    const bucket = buckets.get(section) ?? [];
    bucket.push(entry);
    buckets.set(section, bucket);
  }
  return PROPS_SECTIONS.filter((section) => (buckets.get(section.id) ?? []).length > 0).map(
    (section) => ({
      id: section.id,
      label: labelFor(section.id),
      fields: buckets.get(section.id) ?? [],
    })
  );
}

// ── editor units (D017 / WP30) ──────────────────────────────────────────────
// The IR stores millimetres; the editor unit is presentation only. 1 in = 25.4
// mm, 1 pt = 1/72 in, 1 px = 1/96 in (the same factors the canvas precision
// layer uses).
export type EditorUnit = "mm" | "cm" | "in" | "pt" | "px";

export const MM_PER_UNIT: Record<EditorUnit, number> = {
  mm: 1,
  cm: 10,
  in: 25.4,
  pt: 25.4 / 72,
  px: 25.4 / 96,
};

export function isEditorUnit(value: string | undefined): value is EditorUnit {
  return value === "mm" || value === "cm" || value === "in" || value === "pt" || value === "px";
}

/** Contract precision for stored millimetres (3 decimals). */
export function roundMm(value: number): number {
  return Math.round(value * 1000) / 1000;
}

/** Millimetres → editor unit, rounded to 3 decimals (presentation). */
export function mmToUnit(mm: number, unit: EditorUnit): number {
  if (!Number.isFinite(mm)) {
    return 0;
  }
  return Math.round((mm / MM_PER_UNIT[unit]) * 1000) / 1000;
}

/** Editor unit → millimetres, rounded to the contract precision. */
export function unitToMm(value: number, unit: EditorUnit): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return roundMm(value * MM_PER_UNIT[unit]);
}

/** A sensible input step in the editor unit, derived from the millimetre step. */
export function unitStep(mmStep: number | undefined, unit: EditorUnit): number {
  const mm = mmStep ?? 0.5;
  return Math.max(0.01, Math.round((mm / MM_PER_UNIT[unit]) * 1000) / 1000);
}
