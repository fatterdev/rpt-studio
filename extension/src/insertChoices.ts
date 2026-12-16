// Insertion-choice catalog for the canvas insertion flow (D017 / WP25, D019 /
// DM3): the QuickPick groups **Blocks** (the shared catalog order), **Fields**
// (the reportset's declared fields plus the root model leaves, inserted as
// bound Field blocks) and **Collections** (the root model arrays, inserted as
// Repeat blocks with their default alias). Pure data - no `vscode` import - so
// the module loads in plain node and the choice lists are unit-tested
// (scripts/test-insertChoices.mjs).
import { BLOCK_ORDER, BlockType } from "./blocks";
import { blockLabel } from "./blockCopy";
import type { Locale } from "./i18n";
import { ProjectIR } from "./ir";
import { hasDataModel, scopedSuggestions } from "./modelTree";

export interface InsertChoice {
  label: string;
  description: string;
  block: BlockType;
  /** Declared/model field path: only Field choices carry it (bound in the same op). */
  fieldPath?: string;
  /** Model collection: only Repeat choices carry it (with the default alias). */
  collectionPath?: string;
  alias?: string;
  /** Absolute model path of a model-backed choice (provenance). */
  modelPath?: string;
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
  return (ir.fields ?? [])
    .filter((field) => field.path.trim() !== "")
    .map((field) => ({
      label: field.path,
      description: "field",
      block: "Field" as BlockType,
      fieldPath: field.path,
    }));
}

/** The root model leaves as bound Field choices (DM3). */
export function modelFieldChoices(ir: ProjectIR): InsertChoice[] {
  if (!hasDataModel(ir)) {
    return [];
  }
  return scopedSuggestions(ir).modelFields
    .filter((entry) => !!entry.modelPath && !!entry.sourceId)
    .map((entry) => ({
      label: entry.path,
      description: entry.label ? `${entry.type} · ${entry.label}` : String(entry.type),
      block: "Field" as BlockType,
      fieldPath: entry.path,
      modelPath: entry.modelPath,
    }));
}

/** The root model arrays as Repeat choices with their deterministic alias. */
export function modelCollectionChoices(ir: ProjectIR): InsertChoice[] {
  if (!hasDataModel(ir)) {
    return [];
  }
  return scopedSuggestions(ir).modelCollections.map((entry) => ({
    label: entry.path,
    description: entry.label ? `repeat · ${entry.label}` : "repeat",
    block: "Repeat" as BlockType,
    collectionPath: entry.path,
    alias: entry.alias ?? "item",
    modelPath: entry.modelPath,
  }));
}

/** The three groups the host QuickPick renders, in order. */
export function insertChoices(
  ir: ProjectIR,
  locale: Locale = "en"
): {
  blocks: InsertChoice[];
  fields: InsertChoice[];
  collections: InsertChoice[];
} {
  const declared = fieldChoices(ir);
  const seen = new Set(declared.map((choice) => choice.fieldPath));
  const modelFields = modelFieldChoices(ir).filter((choice) => {
    if (!choice.fieldPath || seen.has(choice.fieldPath)) {
      return false;
    }
    seen.add(choice.fieldPath);
    return true;
  });
  return {
    blocks: blockChoices(locale),
    fields: [...declared, ...modelFields],
    collections: modelCollectionChoices(ir),
  };
}
