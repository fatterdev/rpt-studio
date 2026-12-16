// MCP resources (WP22): the schema, the per-reportset definition /
// semantic-view / artifact resources and the node-level template.
//
// The semantic view is computed live for every read (never stored); the
// artifact is packed on demand for file/container reportsets and is the
// sealed file for the sealed form.
import { readFile } from "node:fs/promises";
import * as path from "node:path";
import { findNodeAnywhere } from "../lossLedger";
import { semanticView } from "../coreWasm";
import { scanReportsetPathsCore } from "../reportsetCore";
import {
  McpContext,
  artifactBytes,
  definitionText,
  loadReportsetById,
} from "./workspace";
import { McpError, invalidParams } from "./protocol";
import { redactSecrets } from "../redaction";

export interface ResourceEntry {
  uri: string;
  name: string;
  description?: string;
  mimeType?: string;
}

export interface ResourceTemplate {
  uriTemplate: string;
  name: string;
  description?: string;
  mimeType?: string;
}

export interface ResourceContents {
  uri: string;
  mimeType?: string;
  text?: string;
  blob?: string;
}

const SCHEMA_URI = "reports://schema/v2";
const REPORT_RESOURCE =
  /^reports:\/\/([A-Za-z0-9_-]+)\/(definition|semantic-view|artifact)$/;
const NODE_RESOURCE =
  /^reports:\/\/([A-Za-z0-9_-]+)\/nodes\/([A-Za-z0-9_-]+)$/;

let schemaText: string | undefined;

async function readSchema(): Promise<string> {
  if (schemaText === undefined) {
    try {
      schemaText = await readFile(
        path.join(__dirname, "ir-schema-v2.json"),
        "utf8"
      );
    } catch (err) {
      throw new McpError(
        -32603,
        `the bundled ir-schema-v2.json is missing beside the server (run npm run compile): ${
          err instanceof Error ? err.message : String(err)
        }`
      );
    }
  }
  return schemaText;
}

/** Every reportset resource plus the canonical schema. */
export async function listResources(ctx: McpContext): Promise<ResourceEntry[]> {
  const resources: ResourceEntry[] = [
    {
      uri: SCHEMA_URI,
      name: "rpt-studio v2 schema",
      description:
        "Canonical JSON Schema (draft 2020-12) of the .rpts v2 document",
      mimeType: "application/schema+json",
    },
  ];
  const candidates = await scanReportsetPathsCore(ctx.fs, ctx.workspace);
  const seen = new Set<string>();
  for (const candidate of candidates) {
    if (candidate.error) {
      continue;
    }
    if (seen.has(candidate.id)) {
      continue;
    }
    seen.add(candidate.id);
    resources.push(
      {
        uri: `reports://${candidate.id}/definition`,
        name: `${candidate.id} definition`,
        description: `Canonical v2 IR text of reportset "${candidate.id}" (${candidate.form} form)`,
        mimeType: "application/json",
      },
      {
        uri: `reports://${candidate.id}/semantic-view`,
        name: `${candidate.id} semantic view`,
        description: `Live AI-facing projection of "${candidate.id}" (never stored)`,
        mimeType: "application/json",
      },
      {
        uri: `reports://${candidate.id}/artifact`,
        name: `${candidate.id} sealed artifact`,
        description: `The .rptz bytes of "${candidate.id}" (packed on demand)`,
        mimeType: "application/octet-stream",
      }
    );
  }
  return resources;
}

/** The dynamic node-level resource template. */
export function listResourceTemplates(): ResourceTemplate[] {
  return [
    {
      uriTemplate: "reports://{id}/nodes/{nodeId}",
      name: "report-node",
      description:
        "One node of the live document tree (children, table cells and group bands included)",
      mimeType: "application/json",
    },
  ];
}

/** Reads one resource by URI. Unknown URIs and dangling node ids are
 * JSON-RPC errors (invalid params). */
export async function readResource(
  ctx: McpContext,
  uri: string
): Promise<ResourceContents> {
  if (uri === SCHEMA_URI) {
    return {
      uri,
      mimeType: "application/schema+json",
      text: await readSchema(),
    };
  }

  const nodeMatch = NODE_RESOURCE.exec(uri);
  if (nodeMatch) {
    const [, id, nodeId] = nodeMatch;
    const { loaded } = await loadReportsetById(ctx, id);
    const node = findNodeAnywhere(loaded.ir, nodeId);
    if (!node) {
      throw invalidParams(
        `node "${nodeId}" does not exist in reportset "${id}"`
      );
    }
    return {
      uri,
      mimeType: "application/json",
      text: redactSecrets(JSON.stringify(node, null, 2)),
    };
  }

  const reportMatch = REPORT_RESOURCE.exec(uri);
  if (reportMatch) {
    const [, id, part] = reportMatch;
    const { ref, loaded } = await loadReportsetById(ctx, id);
    if (part === "definition") {
      return {
        uri,
        mimeType: "application/json",
        text: redactSecrets(definitionText(loaded)),
      };
    }
    if (part === "semantic-view") {
      const view = semanticView(
        definitionText(loaded),
        id,
        ref.form,
        4
      );
      return {
        uri,
        mimeType: "application/json",
        text: redactSecrets(JSON.stringify(view, null, 2)),
      };
    }
    const bytes = await artifactBytes(ctx, ref, loaded);
    return {
      uri,
      mimeType: "application/octet-stream",
      blob: Buffer.from(bytes).toString("base64"),
    };
  }

  throw invalidParams(
    `unknown resource ${JSON.stringify(uri)}; resources are ${SCHEMA_URI}, ` +
      `reports://{id}/definition, reports://{id}/semantic-view, ` +
      `reports://{id}/artifact and reports://{id}/nodes/{nodeId}`
  );
}
