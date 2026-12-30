// The seven MCP tools (docs/MCP.md): create, modify, declare, import a data
// model, validate, render and package. The tools only orchestrate filesystem +
// JSON; migration, validation, writing, the semantic view, grid recompute,
// pack/unpack, model parsing and rendering all go through the Rust core
// (`coreWasm.ts` / `importers/wasm.ts`). There is no second renderer and no
// stored semantic view.
import {
  IrDataModel,
  IrDataSource,
  IrField,
  IrFieldType,
  IrModelKind,
  IrModelNode,
  IrNode,
  ProjectIR,
  blankIr,
  pageContentSizeMm,
  syncRootFrameToPage,
  walkNodes,
} from "../ir";
import { CanvasOp, applyOp, applyRootProps } from "../canvasOps";
import { defaultAlias } from "../modelTree";
import { declareModelFields, modelSample } from "../modelFields";
import { importWasm } from "../importers/wasm";
import {
  CoreFinding,
  canonicalIrText,
  compileExpr,
  recomputeGrid,
  renderToHtml,
  sampleData,
  semanticView,
  validateReport,
  writeReport,
} from "../coreWasm";
import {
  LoadedReportset,
  packReportsetCore,
  saveReportsetCore,
  scanReportsetPathsCore,
  sha256OfBytes,
} from "../reportsetCore";
import { PathReportsetRef, manifestTextForPack } from "../reportsetPaths";
import {
  McpContext,
  REPORT_ID_PATTERN,
  loadReportsetById,
  readManifestText,
  resolveReportset,
  resolvedPath,
} from "./workspace";
import { isPlainObject } from "./protocol";
import { redactSecrets } from "../redaction";
import { assistedImportTool } from "./aiTools";

export interface ToolDefinition {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
}

export interface ToolTextContent {
  type: "text";
  text: string;
}

export interface ToolCallResult {
  content: ToolTextContent[];
  isError?: boolean;
}

const SEMANTIC_DEPTH = 4;
const PATCHABLE_TOP_LEVEL = new Set([
  "layout",
  "meta",
  "document",
  "pageSetup",
  "fields",
  "dataSources",
  "totals",
]);

const PAGE_SIZES = ["A4", "A5", "Letter", "Legal"];
const FIELD_TYPES = ["string", "number", "date", "boolean"];

// The model formats of `rpt_model_core::ModelFormat` (docs/formats/data-model.md
// §1): canonical ids plus the documented aliases, mapped to the canonical id.
const MODEL_FORMATS: Record<string, string> = {
  "json-schema": "json-schema",
  jsonschema: "json-schema",
  json_schema: "json-schema",
  "json-sample": "json-sample",
  jsonsample: "json-sample",
  json_sample: "json-sample",
  xsd: "xsd",
  "xml-schema": "xsd",
  xml: "xml",
  "xml-sample": "xml",
  xmlsample: "xml",
  csv: "csv",
  tsv: "tsv",
  tab: "tsv",
  "tab-separated": "tsv",
  dataset: "dataset",
  "data-set": "dataset",
};

const MODEL_FORMAT_IDS = [
  "json-schema",
  "json-sample",
  "xsd",
  "xml",
  "csv",
  "tsv",
  "dataset",
];

// The data-source kind a format defaults to when the caller does not override
// it (the same mapping the designer's import command uses).
const MODEL_FORMAT_KIND: Record<string, string> = {
  "json-schema": "json",
  "json-sample": "json",
  xsd: "xsd",
  xml: "xml",
  csv: "csv",
  tsv: "csv",
  dataset: "dataset",
};

function resolveModelFormat(value: string): string | undefined {
  return MODEL_FORMATS[value.trim().toLowerCase()];
}

function decodeBase64(value: string): Uint8Array | ToolCallResult {
  const compact = value.replace(/\s+/g, "");
  if (
    compact.length === 0 ||
    compact.length % 4 !== 0 ||
    !/^[A-Za-z0-9+/]*={0,2}$/.test(compact)
  ) {
    return fail("params.invalid", '"contentBase64" is not valid base64');
  }
  return new Uint8Array(Buffer.from(compact, "base64"));
}

function jsonText(value: unknown): string {
  // PR8: every MCP response is a serialized surface. The redaction runs on the
  // serialized text so a credential cannot survive in a nested string, an
  // error message or a rendered HTML payload.
  return redactSecrets(JSON.stringify(value, null, 2));
}

/** The producer-side guard: data-source documentation is inert but still a
 * serialized surface; the importers apply the same rule (rptz §3, WP11). */
function redactDataSources(ir: ProjectIR): void {
  if (!Array.isArray(ir.dataSources)) {
    return; // a malformed patch is the validator's loud failure, not a crash
  }
  for (const source of ir.dataSources) {
    if (source.query) {
      source.query = redactSecrets(source.query);
    }
    if (source.description) {
      source.description = redactSecrets(source.description);
    }
  }
}

function ok(value: unknown): ToolCallResult {
  return { content: [{ type: "text", text: jsonText(value) }] };
}

function errorFinding(code: string, message: string): CoreFinding {
  return { severity: "error", code, message };
}

function fail(
  code: string,
  message: string,
  warnings: CoreFinding[] = []
): ToolCallResult {
  return {
    content: [
      { type: "text", text: jsonText({ errors: [errorFinding(code, message)], warnings }) },
    ],
    isError: true,
  };
}

function findingsFailure(
  errors: CoreFinding[],
  warnings: CoreFinding[] = []
): ToolCallResult {
  return {
    content: [{ type: "text", text: jsonText({ errors, warnings }) }],
    isError: true,
  };
}

function writeFailure(ir: unknown, err: unknown): ToolCallResult {
  const report = validateReport(
    typeof ir === "string" ? ir : JSON.stringify(ir)
  );
  const message = err instanceof Error ? err.message : String(err);
  const errors =
    report.errors.length > 0
      ? report.errors
      : [errorFinding("write.failed", message)];
  return findingsFailure(errors, report.warnings);
}

function requireString(
  args: Record<string, unknown>,
  key: string
): string | ToolCallResult {
  const value = args[key];
  if (typeof value !== "string" || value.trim().length === 0) {
    return fail("params.invalid", `"${key}" must be a non-empty string`);
  }
  return value;
}

function isToolFailure(value: unknown): value is ToolCallResult {
  return isPlainObject(value) && Array.isArray(value.content) && value.isError === true;
}

function optionalString(
  value: unknown,
  key: string
): string | undefined | ToolCallResult {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (typeof value !== "string") {
    return fail("params.invalid", `"${key}" must be a string`);
  }
  return value;
}

function optionalBoolean(
  value: unknown,
  key: string
): boolean | undefined | ToolCallResult {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (typeof value !== "boolean") {
    return fail("params.invalid", `"${key}" must be a boolean`);
  }
  return value;
}

function optionalNumber(
  value: unknown,
  key: string
): number | undefined | ToolCallResult {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return fail("params.invalid", `"${key}" must be a finite number`);
  }
  return value;
}

function semantic(ir: ProjectIR, id: string, form: string): unknown {
  return semanticView(canonicalIrText(ir), id, form, SEMANTIC_DEPTH);
}

// ── create_report ────────────────────────────────────────────────────────────

function stripPositioned(ir: ProjectIR): void {
  walkNodes(ir, (node) => {
    delete node.frame;
    delete node.gridRef;
    delete node.role;
    delete node.behavior;
  });
}

async function createReport(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  if (!REPORT_ID_PATTERN.test(id)) {
    return fail(
      "report.id",
      `report id ${JSON.stringify(id)} must match ^[A-Za-z0-9_-]+$ (the id is the file stem)`
    );
  }
  const nameValue = optionalString(args.name, "name");
  if (isToolFailure(nameValue)) {
    return nameValue;
  }
  const layoutValue = args.layout;
  if (
    layoutValue !== undefined &&
    layoutValue !== "positioned" &&
    layoutValue !== "flow"
  ) {
    return fail("params.invalid", '"layout" must be "positioned" or "flow"');
  }
  const layout = (layoutValue as "positioned" | "flow" | undefined) ?? "positioned";
  const page = args.page;
  if (page !== undefined && !isPlainObject(page)) {
    return fail("params.invalid", '"page" must be an object');
  }
  const pageArgs = (page ?? {}) as Record<string, unknown>;
  const gridColumnsValue = optionalNumber(pageArgs.gridColumns, "page.gridColumns");
  if (isToolFailure(gridColumnsValue)) {
    return gridColumnsValue;
  }
  const gridColumns = gridColumnsValue ?? 12;
  if (!Number.isInteger(gridColumns) || gridColumns < 1) {
    return fail("params.invalid", '"page.gridColumns" must be an integer >= 1');
  }

  // Refuse an existing reportset id in any form: the product never writes a
  // second canonical form beside a reportset (rptz §9).
  const existing = (await scanReportsetPathsCore(ctx.fs, ctx.workspace)).find(
    (candidate) => candidate.id.toLowerCase() === id.toLowerCase()
  );
  if (existing) {
    const path =
      existing.ambiguous?.rptsPath ??
      existing.manifestPath ??
      existing.sealedPath ??
      existing.rootPath;
    return fail(
      "report.exists",
      `reportset "${id}" already exists as the ${existing.form} form at ${path}; ` +
        `use modify_report_layout to edit it or choose another id`
    );
  }

  const ir = blankIr();
  const previousContent = pageContentSizeMm(ir.pageSetup);
  ir.layout = layout;
  ir.meta.name = nameValue ?? id;

  if (pageArgs.size !== undefined) {
    const size = pageArgs.size;
    if (typeof size === "string") {
      if (!PAGE_SIZES.includes(size)) {
        return fail(
          "params.invalid",
          `"page.size" must be one of ${PAGE_SIZES.join(", ")} or { width, height }`
        );
      }
      ir.pageSetup.size = size as typeof ir.pageSetup.size;
    } else if (isPlainObject(size)) {
      const width = optionalNumber(size.width, "page.size.width");
      const height = optionalNumber(size.height, "page.size.height");
      if (isToolFailure(width) || isToolFailure(height)) {
        return isToolFailure(width) ? width : (height as ToolCallResult);
      }
      if (width === undefined || height === undefined) {
        return fail(
          "params.invalid",
          '"page.size" must be a preset name or { width, height } in mm'
        );
      }
      ir.pageSetup.size = { width, height };
    } else {
      return fail("params.invalid", '"page.size" must be a preset name or an object');
    }
  }

  if (pageArgs.margins !== undefined) {
    const margins = pageArgs.margins;
    if (!isPlainObject(margins)) {
      return fail("params.invalid", '"page.margins" must be an object');
    }
    for (const side of ["top", "right", "bottom", "left"] as const) {
      const value = optionalNumber(margins[side], `page.margins.${side}`);
      if (isToolFailure(value)) {
        return value;
      }
      if (value !== undefined) {
        ir.pageSetup.margins[side] = value;
      }
    }
  }

  if (layout === "positioned") {
    ir.pageSetup.grid = { columns: gridColumns };
  } else {
    delete ir.pageSetup.grid;
    delete ir.pageSetup.columns;
  }

  if (args.tree !== undefined) {
    if (!isPlainObject(args.tree)) {
      return fail("params.invalid", '"tree" must be a document node object');
    }
    ir.document = args.tree as unknown as IrNode;
  }
  if (layout === "flow") {
    stripPositioned(ir);
  }
  if (args.tree === undefined) {
    // The blank document's root/section frames are the page content box; a
    // custom page size/margins must move them with the page.
    syncRootFrameToPage(ir, previousContent);
  }
  redactDataSources(ir);

  let text: string;
  try {
    text = writeReport(JSON.stringify(ir));
  } catch (err) {
    return writeFailure(ir, err);
  }

  const dir = `${ctx.workspace}/${id}`;
  const manifest = `${dir}/${id}.rpts`;
  const ref = {
    id,
    form: "file" as const,
    rootPath: dir,
    manifestPath: manifest,
  };
  try {
    await saveReportsetCore(ctx.fs, ref, ir, {}, undefined, text);
  } catch (err) {
    return fail(
      "report.write",
      `cannot write ${manifest}: ${err instanceof Error ? err.message : String(err)}`
    );
  }
  return ok({
    id,
    form: "file",
    path: manifest,
    definition: text,
    semanticView: semantic(ir, id, "file"),
  });
}

// ── modify_report_layout ─────────────────────────────────────────────────────

/** RFC 7386 merge patch: objects merge, `null` removes, everything else
 * (arrays included) replaces. */
function mergePatch(target: unknown, patch: unknown): unknown {
  if (!isPlainObject(patch)) {
    return patch;
  }
  const result: Record<string, unknown> = isPlainObject(target)
    ? { ...target }
    : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) {
      delete result[key];
    } else {
      result[key] = mergePatch(result[key], value);
    }
  }
  return result;
}

async function modifyReportLayout(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  const opsValue = args.ops;
  if (opsValue !== undefined && !Array.isArray(opsValue)) {
    return fail("params.invalid", '"ops" must be an array of canvas ops');
  }
  const ops = (opsValue ?? []) as CanvasOp[];
  if (args.setRoot !== undefined && !isPlainObject(args.setRoot)) {
    return fail("params.invalid", '"setRoot" must be an object of page props');
  }
  const setRoot = args.setRoot as Record<string, unknown> | undefined;
  const patchValue = args.patch;
  if (patchValue !== undefined && !isPlainObject(patchValue)) {
    return fail("params.invalid", '"patch" must be a JSON object (RFC 7386)');
  }
  const patch = patchValue as Record<string, unknown> | undefined;
  if (patch) {
    for (const key of Object.keys(patch)) {
      if (key === "id" || key === "schemaVersion") {
        return fail(
          "patch.protected",
          `"${key}" is protected and cannot be patched`
        );
      }
      if (!PATCHABLE_TOP_LEVEL.has(key)) {
        return fail(
          "patch.unsupported",
          `"${key}" is not patchable; the patchable top-level keys are ` +
            [...PATCHABLE_TOP_LEVEL].join(", ")
        );
      }
    }
  }

  const { ref, loaded } = await loadReportsetById(ctx, id);
  let ir = loaded.ir;
  let applied = 0;
  const opKinds = new Set([
    "insert",
    "move",
    "remove",
    "duplicate",
    "setProps",
    "resolveLoss",
  ]);
  for (const op of ops) {
    if (!isPlainObject(op) || typeof op.op !== "string" || !opKinds.has(op.op)) {
      return fail(
        "params.invalid",
        `each canvas op must be an object with op in ${[...opKinds].join(", ")}`
      );
    }
    // resolveLoss writes a Rhai script: compile-gate it on the same sandboxed
    // engine the runtime evaluates with, before the ledger row leaves.
    if (op.op === "resolveLoss") {
      const patch = op.patch;
      if (isPlainObject(patch)) {
        const script =
          patch.kind === "binding" || patch.kind === "visibility"
            ? patch.expr
            : patch.kind === "filter"
              ? patch.filter
              : undefined;
        if (isPlainObject(script) && typeof script.source === "string") {
          try {
            compileExpr(script.source);
          } catch (err) {
            return fail(
              "op.failed",
              `resolveLoss script does not compile: ${
                err instanceof Error ? err.message : String(err)
              }`
            );
          }
        }
      }
    }
    const result = applyOp(ir, op);
    if (!result.ok) {
      return fail(
        "op.failed",
        `canvas op ${JSON.stringify(op)} failed: ${result.reason ?? "unknown reason"}`
      );
    }
    ir = result.ir;
    applied += 1;
  }

  if (setRoot) {
    applyRootProps(ir, setRoot);
  }

  let patched = false;
  if (patch) {
    const base = JSON.parse(JSON.stringify(ir)) as unknown;
    ir = mergePatch(base, patch) as ProjectIR;
    patched = true;
  }

  let grid;
  try {
    grid = recomputeGrid(JSON.stringify(ir));
  } catch (err) {
    return writeFailure(ir, err);
  }
  ir = grid.ir;
  redactDataSources(ir);

  let text: string;
  try {
    text = writeReport(JSON.stringify(ir));
  } catch (err) {
    return writeFailure(ir, err);
  }

  const saved = await saveReportsetCore(
    ctx.fs,
    ref,
    ir,
    loaded.assets,
    loaded.sampleData,
    text
  );
  return ok({
    id,
    form: saved.ref.form,
    path: resolvedPath(saved.ref),
    changed: { ops: applied, patched, gridFrames: grid.changed },
    semanticView: semantic(ir, id, saved.ref.form),
  });
}

// ── declare_data_source ──────────────────────────────────────────────────────

function applyOptional(
  target: Record<string, unknown>,
  key: string,
  value: unknown
): void {
  if (value === null) {
    delete target[key];
  } else if (value !== undefined) {
    target[key] = value;
  }
}

async function declareDataSource(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  const sourceIdOrFailure = requireString(args, "sourceId");
  if (isToolFailure(sourceIdOrFailure)) {
    return sourceIdOrFailure;
  }
  const sourceId = sourceIdOrFailure;
  if (!REPORT_ID_PATTERN.test(sourceId)) {
    return fail(
      "params.invalid",
      `"sourceId" must match ^[A-Za-z0-9_-]+$ (data source ids share the node id grammar)`
    );
  }
  const kindOrFailure = requireString(args, "kind");
  if (isToolFailure(kindOrFailure)) {
    return kindOrFailure;
  }
  const kind = kindOrFailure;
  const query = optionalString(args.query, "query");
  if (isToolFailure(query)) {
    return query;
  }
  const description = optionalString(args.description, "description");
  if (isToolFailure(description)) {
    return description;
  }
  const modelValue = args.model;
  if (
    modelValue !== undefined &&
    modelValue !== null &&
    !isPlainObject(modelValue)
  ) {
    return fail("params.invalid", '"model" must be a model object or null');
  }
  const fieldsValue = args.fields;
  if (fieldsValue !== undefined && !Array.isArray(fieldsValue)) {
    return fail("params.invalid", '"fields" must be an array');
  }
  const fields = (fieldsValue ?? []) as Record<string, unknown>[];
  for (const field of fields) {
    if (!isPlainObject(field)) {
      return fail("params.invalid", "each field declaration must be an object");
    }
  }

  const { ref, loaded } = await loadReportsetById(ctx, id);
  const ir = loaded.ir;

  const existingSource = ir.dataSources.find((source) => source.id === sourceId);
  if (existingSource) {
    existingSource.kind = kind;
    if (query !== undefined) {
      existingSource.query = query;
    }
    if (description !== undefined) {
      existingSource.description = description;
    }
    // The model upserts with the source: absent keeps the current one, null
    // clears it, an object replaces it (validated by the Rust core on write).
    if (modelValue === null) {
      delete existingSource.model;
    } else if (modelValue !== undefined) {
      existingSource.model = modelValue as unknown as IrDataModel;
    }
  } else {
    const source: IrDataSource = { id: sourceId, kind };
    if (query !== undefined) {
      source.query = query;
    }
    if (description !== undefined) {
      source.description = description;
    }
    if (modelValue !== undefined && modelValue !== null) {
      source.model = modelValue as unknown as IrDataModel;
    }
    ir.dataSources.push(source);
  }

  for (const declaration of fields) {
    const pathOrFailure = requireString(declaration, "path");
    if (isToolFailure(pathOrFailure)) {
      return pathOrFailure;
    }
    const path = pathOrFailure;
    const typeValue = declaration.type;
    if (
      typeValue !== undefined &&
      (typeof typeValue !== "string" || !FIELD_TYPES.includes(typeValue))
    ) {
      return fail(
        "params.invalid",
        `field "${path}" type must be one of ${FIELD_TYPES.join(", ")}`
      );
    }
    const label = optionalString(declaration.label, `fields.${path}.label`);
    if (isToolFailure(label)) {
      return label;
    }
    const fieldDescription = optionalString(
      declaration.description,
      `fields.${path}.description`
    );
    if (isToolFailure(fieldDescription)) {
      return fieldDescription;
    }
    const fieldSourceId = optionalString(
      declaration.sourceId,
      `fields.${path}.sourceId`
    );
    if (isToolFailure(fieldSourceId)) {
      return fieldSourceId;
    }
    const prompt = optionalString(declaration.prompt, `fields.${path}.prompt`);
    if (isToolFailure(prompt)) {
      return prompt;
    }
    const multi = optionalBoolean(declaration.multi, `fields.${path}.multi`);
    if (isToolFailure(multi)) {
      return multi;
    }
    const format = declaration.format;
    if (
      format !== undefined &&
      format !== null &&
      (!isPlainObject(format) ||
        typeof format.kind !== "string" ||
        typeof format.pattern !== "string")
    ) {
      return fail(
        "params.invalid",
        `field "${path}" format must be { kind, pattern }`
      );
    }
    const defaultValue = declaration.default;
    if (
      defaultValue !== undefined &&
      defaultValue !== null &&
      typeof defaultValue !== "string" &&
      typeof defaultValue !== "number" &&
      typeof defaultValue !== "boolean"
    ) {
      return fail(
        "params.invalid",
        `field "${path}" default must be a string, number or boolean`
      );
    }

    const existingField = ir.fields.find((field) => field.path === path);
    if (existingField) {
      if (typeValue !== undefined) {
        existingField.type = typeValue as IrField["type"];
      }
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "label",
        label
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "description",
        fieldDescription
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "sourceId",
        fieldSourceId
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "format",
        format
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "prompt",
        prompt
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "default",
        defaultValue
      );
      applyOptional(
        existingField as unknown as Record<string, unknown>,
        "multi",
        multi
      );
    } else {
      const field: IrField = {
        path,
        type: (typeValue as IrField["type"] | undefined) ?? "string",
      };
      if (label !== undefined) {
        field.label = label;
      }
      if (fieldDescription !== undefined) {
        field.description = fieldDescription;
      }
      if (fieldSourceId !== undefined) {
        field.sourceId = fieldSourceId;
      }
      if (format !== undefined && format !== null) {
        field.format = format as unknown as IrField["format"];
      }
      if (prompt !== undefined) {
        field.prompt = prompt;
      }
      if (defaultValue !== undefined && defaultValue !== null) {
        field.default = defaultValue;
      }
      if (multi !== undefined) {
        field.multi = multi;
      }
      ir.fields.push(field);
    }
  }
  redactDataSources(ir);

  let text: string;
  try {
    text = writeReport(JSON.stringify(ir));
  } catch (err) {
    return writeFailure(ir, err);
  }
  const saved = await saveReportsetCore(
    ctx.fs,
    ref,
    ir,
    loaded.assets,
    loaded.sampleData,
    text
  );
  return ok({
    id,
    dataSources: ir.dataSources,
    fields: ir.fields,
    semanticView: semantic(ir, id, saved.ref.form),
  });
}

// ── import_data_model ────────────────────────────────────────────────────────

async function importDataModel(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  const sourceIdOrFailure = requireString(args, "sourceId");
  if (isToolFailure(sourceIdOrFailure)) {
    return sourceIdOrFailure;
  }
  const sourceId = sourceIdOrFailure;
  if (!REPORT_ID_PATTERN.test(sourceId)) {
    return fail(
      "params.invalid",
      `"sourceId" must match ^[A-Za-z0-9_-]+$ (data source ids share the node id grammar)`
    );
  }
  const formatOrFailure = requireString(args, "format");
  if (isToolFailure(formatOrFailure)) {
    return formatOrFailure;
  }
  const format = resolveModelFormat(formatOrFailure);
  if (!format) {
    return fail(
      "params.invalid",
      `"format" must be one of ${MODEL_FORMAT_IDS.join(", ")} (aliases accepted)`
    );
  }
  const content = optionalString(args.content, "content");
  if (isToolFailure(content)) {
    return content;
  }
  const contentBase64 = optionalString(args.contentBase64, "contentBase64");
  if (isToolFailure(contentBase64)) {
    return contentBase64;
  }
  if ((content === undefined) === (contentBase64 === undefined)) {
    return fail(
      "params.invalid",
      'provide exactly one of "content" (UTF-8 text) or "contentBase64" (base64 bytes)'
    );
  }
  let bytes: Uint8Array;
  if (content !== undefined) {
    bytes = new Uint8Array(Buffer.from(content, "utf8"));
  } else {
    const decoded = decodeBase64(contentBase64 as string);
    if (isToolFailure(decoded)) {
      return decoded;
    }
    bytes = decoded;
  }
  const kindValue = optionalString(args.kind, "kind");
  if (isToolFailure(kindValue)) {
    return kindValue;
  }
  const description = optionalString(args.description, "description");
  if (isToolFailure(description)) {
    return description;
  }
  const declareFieldsValue = optionalBoolean(args.declareFields, "declareFields");
  if (isToolFailure(declareFieldsValue)) {
    return declareFieldsValue;
  }

  let model: IrDataModel;
  try {
    model = JSON.parse(
      importWasm().import_data_model(format, bytes)
    ) as IrDataModel;
  } catch (err) {
    // The core's message is `<code> at <path>: <message>` — a structured
    // parser failure, never a guessed shape.
    return fail(
      "model.parse",
      err instanceof Error ? err.message : String(err)
    );
  }

  const { ref, loaded } = await loadReportsetById(ctx, id);
  const ir = loaded.ir;
  const kind = kindValue ?? MODEL_FORMAT_KIND[format] ?? "dataset";
  const existingSource = ir.dataSources.find((source) => source.id === sourceId);
  if (existingSource) {
    existingSource.kind = kind;
    if (description !== undefined) {
      existingSource.description = description;
    }
    existingSource.model = model;
  } else {
    const source: IrDataSource = { id: sourceId, kind, model };
    if (description !== undefined) {
      source.description = description;
    }
    ir.dataSources.push(source);
  }

  const declaredFields =
    declareFieldsValue === false ? 0 : declareModelFields(ir, sourceId, model);
  redactDataSources(ir);

  let text: string;
  try {
    text = writeReport(JSON.stringify(ir));
  } catch (err) {
    return writeFailure(ir, err);
  }
  const saved = await saveReportsetCore(
    ctx.fs,
    ref,
    ir,
    loaded.assets,
    loaded.sampleData,
    text
  );
  return ok({
    id,
    dataSources: ir.dataSources,
    fields: ir.fields,
    declaredFields,
    sample: modelSample(ir),
    semanticView: semantic(ir, id, saved.ref.form),
  });
}

// ── validate_report ──────────────────────────────────────────────────────────

async function validateReportTool(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  if (args.definition !== undefined) {
    let text: string;
    if (typeof args.definition === "string") {
      text = args.definition;
    } else if (isPlainObject(args.definition)) {
      text = JSON.stringify(args.definition);
    } else {
      return fail("params.invalid", '"definition" must be a JSON string or object');
    }
    const report = validateReport(text);
    return ok({
      ok: report.errors.length === 0,
      errors: report.errors,
      warnings: report.warnings,
    });
  }
  if (args.id !== undefined) {
    const idOrFailure = requireString(args, "id");
    if (isToolFailure(idOrFailure)) {
      return idOrFailure;
    }
    const id = idOrFailure;
    // Read the manifest without loading the IR: an invalid document must
    // surface its structured findings, not fail at the reader boundary.
    const ref = await resolveReportset(ctx, id);
    const text = await readManifestText(ctx, ref);
    const report = validateReport(text);
    return ok({
      ok: report.errors.length === 0,
      errors: report.errors,
      warnings: report.warnings,
    });
  }
  return fail("params.invalid", 'provide either "id" or "definition"');
}

// ── render_preview ───────────────────────────────────────────────────────────

async function renderPreview(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  const { loaded } = await loadReportsetById(ctx, id);
  const text = canonicalIrText(loaded.ir);

  let data: unknown;
  if (args.data === undefined) {
    data = sampleData(text);
  } else if (typeof args.data === "string") {
    try {
      data = JSON.parse(args.data) as unknown;
    } catch (err) {
      return fail(
        "params.invalid",
        `"data" is not valid JSON: ${err instanceof Error ? err.message : String(err)}`
      );
    }
  } else {
    data = args.data;
  }

  let rendered;
  try {
    rendered = renderToHtml(
      text,
      JSON.stringify(data ?? null),
      JSON.stringify({ assets: loaded.assets })
    );
  } catch (err) {
    return fail(
      "render.failed",
      `render_to_html failed: ${err instanceof Error ? err.message : String(err)}`
    );
  }
  return ok({ id, html: rendered.html, warnings: rendered.warnings });
}

// ── package_report ───────────────────────────────────────────────────────────

async function packageReport(
  ctx: McpContext,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  const idOrFailure = requireString(args, "id");
  if (isToolFailure(idOrFailure)) {
    return idOrFailure;
  }
  const id = idOrFailure;
  const { ref, loaded } = await loadReportsetById(ctx, id);

  let bytes: Uint8Array;
  try {
    if (ref.form === "sealed") {
      if (!ref.sealedPath) {
        return fail("report.form", `reportset "${id}" is sealed but has no .rptz path`);
      }
      bytes = await ctx.fs.readFile(ref.sealedPath);
    } else {
      const manifestText = manifestTextForPack(
        { migrated: loaded.migrated, manifestText: loaded.manifestText },
        false
      );
      bytes = await packArtifact(ctx, ref, loaded, manifestText);
    }
  } catch (err) {
    return fail(
      "package.failed",
      `cannot pack "${id}": ${err instanceof Error ? err.message : String(err)}`
    );
  }

  // The artifact is an export copy, never a second canonical form beside the
  // reportset (rptz §9): `<workspace>/export/mcp/<id>.rptz`.
  const outDir = `${ctx.workspace}/export/mcp`;
  const outPath = `${outDir}/${id}.rptz`;
  try {
    await ctx.fs.mkdir(outDir);
    await ctx.fs.writeFile(outPath, bytes);
  } catch (err) {
    return fail(
      "package.write",
      `cannot write ${outPath}: ${err instanceof Error ? err.message : String(err)}`
    );
  }
  const digest = sha256OfBytes(bytes);
  return ok({
    id,
    path: outPath,
    size: bytes.length,
    sha256: digest,
    artifactUri: `reports://${id}/artifact`,
  });
}

async function packArtifact(
  ctx: McpContext,
  ref: PathReportsetRef,
  loaded: LoadedReportset,
  manifestText: string | undefined
): Promise<Uint8Array> {
  return packReportsetCore(
    ctx.fs,
    ref,
    loaded.ir,
    loaded.assets,
    loaded.sampleData,
    manifestText
  );
}

// ── registry ─────────────────────────────────────────────────────────────────

export const TOOLS: ToolDefinition[] = [
  {
    name: "create_report",
    description:
      "Create a new reportset in the workspace. Defaults follow the D015 §13 AI " +
      "conventions: positioned layout, A4, 20 mm margins, a 12-column grid. " +
      "Writes the file form (<workspace>/<id>/<id>.rpts) plus loss-ledger.md and " +
      "returns the canonical definition and the live semantic view. An existing " +
      "id in any form is a loud error.",
    inputSchema: {
      type: "object",
      properties: {
        id: {
          type: "string",
          description: "Report id (the file stem): ^[A-Za-z0-9_-]+$",
        },
        name: { type: "string", description: "meta.name (defaults to the id)" },
        layout: {
          type: "string",
          enum: ["positioned", "flow"],
          default: "positioned",
        },
        page: {
          type: "object",
          properties: {
            size: {
              oneOf: [
                { type: "string", enum: ["A4", "A5", "Letter", "Legal"] },
                {
                  type: "object",
                  properties: {
                    width: { type: "number", minimum: 0 },
                    height: { type: "number", minimum: 0 },
                  },
                  required: ["width", "height"],
                  additionalProperties: false,
                },
              ],
              description: "Page preset or custom millimetres (default A4)",
            },
            margins: {
              type: "object",
              properties: {
                top: { type: "number", minimum: 0 },
                right: { type: "number", minimum: 0 },
                bottom: { type: "number", minimum: 0 },
                left: { type: "number", minimum: 0 },
              },
              additionalProperties: false,
            },
            gridColumns: { type: "integer", minimum: 1, default: 12 },
          },
          additionalProperties: false,
        },
        tree: {
          type: "object",
          description:
            "The document root node (a v2 IrNode). Omit for the blank section.",
        },
      },
      required: ["id"],
      additionalProperties: false,
    },
  },
  {
    name: "modify_report_layout",
    description:
      "Edit a reportset through canvas ops, page props and/or an RFC 7386 merge " +
      "patch. Form-transparent: file, container and sealed reportsets are all " +
      "edited in memory and written back to their canonical form (sealed is " +
      "unpacked → edited → repacked). gridRef wins over a stale frame: the Rust " +
      "core recomputes frame.x/frame.width before validation. On any error the " +
      "structured findings are returned and nothing is written.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string" },
        ops: {
          type: "array",
          description:
            "Canvas ops: insert, move, remove, duplicate, setProps, resolveLoss.",
          items: { type: "object" },
        },
        setRoot: {
          type: "object",
          description:
            "Page props (applyRootProps keys): size, width, height, margin.*, " +
            "grid.columns, runningHeader, runningFooter, showPageNumbers, columns.",
        },
        patch: {
          type: "object",
          description:
            "RFC 7386 merge patch over the v2 document. Patchable top-level " +
            "keys: layout, meta, document, pageSetup, fields, dataSources, totals.",
        },
      },
      required: ["id"],
      additionalProperties: false,
    },
  },
  {
    name: "declare_data_source",
    description:
      "Declare or update a data source and its field contract (declarative and " +
      "inert — the server never executes a query). Upserts dataSources[] by id " +
      "(including an optional neutral model tree) and fields[] by path, " +
      "preserving untouched members, then validates and writes the canonical form.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string", description: "Report id" },
        sourceId: {
          type: "string",
          description: "dataSources[].id (^[A-Za-z0-9_-]+$)",
        },
        kind: {
          type: "string",
          description: "Source kind (open set: sql, nosql, rest, file, …)",
        },
        query: {
          type: "string",
          description: "Query/endpoint text, documentation only (never executed)",
        },
        description: { type: "string" },
        fields: {
          type: "array",
          items: {
            type: "object",
            properties: {
              path: { type: "string" },
              type: {
                type: "string",
                enum: ["string", "number", "date", "boolean"],
                default: "string",
              },
              label: { type: "string" },
              description: { type: "string" },
              sourceId: { type: "string" },
              format: {
                type: "object",
                properties: {
                  kind: {
                    type: "string",
                    enum: ["number", "date", "boolean"],
                  },
                  pattern: { type: "string" },
                },
                required: ["kind", "pattern"],
                additionalProperties: false,
              },
              prompt: { type: "string" },
              default: {},
              multi: { type: "boolean" },
            },
            required: ["path"],
            additionalProperties: false,
          },
        },
        model: {
          type: ["object", "null"],
          description:
            "The neutral data model (rpts-v2 §9.1): { version?, root: { name, kind, ... } }. " +
            "Absent keeps the current model, null clears it; the Rust core validates it.",
          properties: {
            version: { type: "integer", minimum: 1 },
            root: { type: "object" },
          },
          required: ["root"],
          additionalProperties: false,
        },
      },
      required: ["id", "sourceId", "kind"],
      additionalProperties: false,
    },
  },
  {
    name: "import_data_model",
    description:
      "Parse a neutral data model through the Rust model core and attach it to a " +
      "data source (declarative and inert — the server never opens a connection or " +
      "executes a query). Accepts JSON Schema, a JSON sample, XSD, an XML sample, " +
      "CSV/TSV or a dataset descriptor; upserts dataSources[].model, optionally " +
      "projects the model leaves into fields[], validates, writes the canonical " +
      "form and returns the deterministic model sample plus the live semantic view.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string", description: "Report id" },
        sourceId: {
          type: "string",
          description: "dataSources[].id (^[A-Za-z0-9_-]+$)",
        },
        format: {
          type: "string",
          enum: MODEL_FORMAT_IDS,
          description: "The model input format (docs/formats/data-model.md §1)",
        },
        content: {
          type: "string",
          description: "The model text (UTF-8); exactly one of content/contentBase64",
        },
        contentBase64: {
          type: "string",
          description: "The model bytes as base64; exactly one of content/contentBase64",
        },
        kind: {
          type: "string",
          description:
            "Source kind override (defaults to json, xsd, xml, csv or dataset for the format)",
        },
        description: { type: "string" },
        declareFields: {
          type: "boolean",
          default: true,
          description:
            "Project the model leaves into fields[] (missing paths only; existing fields are preserved)",
        },
      },
      required: ["id", "sourceId", "format"],
      oneOf: [{ required: ["content"] }, { required: ["contentBase64"] }],
      additionalProperties: false,
    },
  },
  {
    name: "validate_report",
    description:
      "Validate a reportset by id (any canonical form) or an inline definition " +
      "(JSON string or object). Returns the Rust core's structured findings: " +
      "hard errors and degradation warnings, each with a stable code, a JSON " +
      "path, the node id when present, expected/actual values and a fix hint.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string", description: "Reportset id (form-transparent)" },
        definition: {
          type: ["string", "object"],
          description: "Inline .rpts definition (JSON text or object)",
        },
      },
      additionalProperties: false,
    },
  },
  {
    name: "render_preview",
    description:
      "Render a reportset to HTML through the client runtime. The data defaults " +
      "to the deterministic sample_data; sealed assets come from the container. " +
      "Returns { id, html, warnings } — warnings are the runtime's typed " +
      "degradations, never silent.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string" },
        data: {
          description:
            "Render data (object, or a JSON string). Defaults to sample_data.",
        },
      },
      required: ["id"],
      additionalProperties: false,
    },
  },
  {
    name: "assisted_import_report",
    description:
      "AI-assisted legacy import: imports a legacy report inside the workspace " +
      "(.rpt/.rdl/.jrxml/.rptdesign/.frx/.mrt/.repx), runs the deterministic " +
      "offline solver (or an OpenAI-compatible provider) over the v2 document " +
      "to resolve open losses autonomously, validates/renders each candidate, " +
      "and writes the canonical reportset plus ai-import-report.json, " +
      "loss-ledger.md and import-report.json. Out-of-scope losses are never " +
      "touched; every resolution is recorded as a decisions[] entry.",
    inputSchema: {
      type: "object",
      properties: {
        sourcePath: {
          type: "string",
          description: "Legacy report path relative to the workspace",
        },
        id: {
          type: "string",
          description: "Report id (default: source stem, sanitized)",
        },
        format: {
          type: "string",
          enum: ["file", "sealed"],
          default: "file",
          description: "Canonical form to write (default: file)",
        },
        provider: {
          type: "string",
          enum: ["heuristic", "openai", "heuristic+openai"],
          default: "heuristic",
        },
        baseUrl: { type: "string" },
        model: { type: "string" },
        maxRounds: { type: "integer", minimum: 1, maximum: 20, default: 4 },
        overwrite: { type: "boolean", default: false },
      },
      required: ["sourcePath"],
      additionalProperties: false,
    },
  },
  {
    name: "package_report",
    description:
      "Pack the reportset into a sealed .rptz artifact at " +
      "<workspace>/export/mcp/<id>.rptz (an export copy, never a second " +
      "canonical form). The manifest bytes are preserved for an unedited v2 " +
      "document; the loss ledger is never packed. Returns " +
      "{ id, path, size, sha256, artifactUri }.",
    inputSchema: {
      type: "object",
      properties: { id: { type: "string" } },
      required: ["id"],
      additionalProperties: false,
    },
  },
];

export function findTool(name: string): ToolDefinition | undefined {
  return TOOLS.find((tool) => tool.name === name);
}

export async function callTool(
  ctx: McpContext,
  name: string,
  args: Record<string, unknown>
): Promise<ToolCallResult> {
  try {
    switch (name) {
      case "create_report":
        return await createReport(ctx, args);
      case "modify_report_layout":
        return await modifyReportLayout(ctx, args);
      case "declare_data_source":
        return await declareDataSource(ctx, args);
      case "import_data_model":
        return await importDataModel(ctx, args);
      case "validate_report":
        return await validateReportTool(ctx, args);
      case "render_preview":
        return await renderPreview(ctx, args);
      case "assisted_import_report":
        return await assistedImportTool(ctx, args);
      case "package_report":
        return await packageReport(ctx, args);
      default:
        return fail("tool.unknown", `unknown tool ${JSON.stringify(name)}`);
    }
  } catch (err) {
    // Tool-level failures are structured findings, never a server crash.
    if (err instanceof Error && err.name === "McpError") {
      return fail("mcp.request", err.message);
    }
    return fail(
      "tool.internal",
      err instanceof Error ? err.message : String(err)
    );
  }
}
