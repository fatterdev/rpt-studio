// Insertion-choice catalog for the canvas insertion flow (D017 / WP25): the
// QuickPick groups **Blocks** (the shared catalog order) and **Fields** (the
// reportset's declared fields, inserted as bound Field blocks). Pure data - no
// `vscode` import - so the module loads in plain node and the choice lists are
// unit-tested (scripts/test-insertChoices.mjs).
import { BLOCK_ORDER, BlockType } from "./blocks";
import { blockLabel } from "./blockCopy";
import type { Locale } from "./i18n";
import { ProjectIR } from "./ir";

export interface InsertChoice {
  label: string;
  description: string;
  block: BlockType;
  /** Declared field path: only Field choices carry it (bound in the same op). */
  fieldPath?: string;
}

/** Every block in catalog order, labelled by the shared block catalog. */
export function blockChoices(locale: Locale = "en"): InsertChoice[] {
  return BLOCK_ORDER.map((block) => ({
    label: blockLabel(block, locale),
    description: block,
    block,
  }));
}

/** The declared fields with a non-empty path, as bound Field choices. */
export function fieldChoices(ir: ProjectIR): InsertChoice[] {
  return ir.fields
    .filter((field) => field.path.trim() !== "")
    .map((field) => ({
      label: field.path,
      description: "field",
      block: "Field" as BlockType,
      fieldPath: field.path,
    }));
}

/** The two groups the host QuickPick renders, in order. */
export function insertChoices(
  ir: ProjectIR,
  locale: Locale = "en"
): {
  blocks: InsertChoice[];
  fields: InsertChoice[];
} {
  return { blocks: blockChoices(locale), fields: fieldChoices(ir) };
}
