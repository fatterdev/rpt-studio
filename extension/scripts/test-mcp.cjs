// WP22 MCP stdio test: spawns the bundled server and speaks newline-delimited
// JSON-RPC 2.0. Covers the eight tools, the resources, the semantic view, the
// grid precedence, the three reportset forms, ambiguity errors and the
// one-canonical-form / ledger-never-packed rules.
//
// Requires `npm run compile` (dist/mcp-server.cjs + dist/ir-schema-v2.json).
const fs = require("fs");
const os = require("os");
const path = require("path");
const { spawn } = require("child_process");

const extRoot = path.resolve(__dirname, "..");
const serverPath = path.join(extRoot, "dist", "mcp-server.cjs");
const schemaPath = path.join(extRoot, "dist", "ir-schema-v2.json");
const wasm = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

let failures = 0;
function check(name, cond, detail) {
  if (cond) {
    console.log(`  ok  ${name}`);
  } else {
    failures++;
    console.error(`FAIL  ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

if (!fs.existsSync(serverPath) || !fs.existsSync(schemaPath)) {
  console.error(
    "FAIL  dist/mcp-server.cjs or dist/ir-schema-v2.json is missing; run `npm run compile` in extension/ first."
  );
  process.exit(1);
}

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const PNG_BYTES = Buffer.from(PNG_BASE64, "base64");

class McpClient {
  constructor(workspace) {
    this.proc = spawn(process.execPath, [serverPath, "--workspace", workspace], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.nextId = 1;
    this.pending = new Map();
    this.buffer = "";
    this.stderr = "";
    this.exitCode = undefined;
    this.proc.stdout.setEncoding("utf8");
    this.proc.stdout.on("data", (chunk) => this.onData(chunk));
    this.proc.stderr.setEncoding("utf8");
    this.proc.stderr.on("data", (chunk) => {
      this.stderr += chunk;
    });
    this.proc.on("exit", (code) => {
      this.exitCode = code;
      for (const { reject } of this.pending.values()) {
        reject(new Error(`server exited (${code}) before the response`));
      }
      this.pending.clear();
    });
  }

  onData(chunk) {
    this.buffer += chunk;
    const lines = this.buffer.split("\n");
    this.buffer = lines.pop() ?? "";
    for (const raw of lines) {
      const line = raw.replace(/\r$/, "");
      if (!line.trim()) {
        continue;
      }
      let message;
      try {
        message = JSON.parse(line);
      } catch (err) {
        console.error(`FAIL  server wrote a non-JSON stdout line: ${line}`);
        failures++;
        continue;
      }
      if (message.id === undefined || message.id === null) {
        continue;
      }
      const pending = this.pending.get(message.id);
      if (!pending) {
        continue;
      }
      this.pending.delete(message.id);
      clearTimeout(pending.timer);
      pending.resolve(message);
    }
  }

  request(method, params) {
    const id = this.nextId++;
    const payload = { jsonrpc: "2.0", id, method };
    if (params !== undefined) {
      payload.params = params;
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`timeout waiting for ${method} (id ${id})`));
      }, 30000);
      this.pending.set(id, { resolve, reject, timer });
      this.proc.stdin.write(`${JSON.stringify(payload)}\n`);
    });
  }

  notify(method, params) {
    const payload = { jsonrpc: "2.0", method };
    if (params !== undefined) {
      payload.params = params;
    }
    this.proc.stdin.write(`${JSON.stringify(payload)}\n`);
  }

  async tool(name, args) {
    const response = await this.request("tools/call", {
      name,
      arguments: args,
    });
    if (response.error) {
      return { rpcError: response.error, isError: true, text: response.error.message };
    }
    const result = response.result;
    const text = result.content?.[0]?.text ?? "";
    let value;
    try {
      value = JSON.parse(text);
    } catch {
      value = undefined;
    }
    return { ...result, isError: !!result.isError, text, value };
  }

  async read(uri) {
    const response = await this.request("resources/read", { uri });
    return response;
  }

  async close() {
    this.notify("exit");
    await new Promise((resolve) => {
      if (this.exitCode !== undefined) {
        resolve();
        return;
      }
      const timer = setTimeout(resolve, 5000);
      this.proc.once("exit", () => {
        clearTimeout(timer);
        resolve();
      });
    });
  }
}

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

async function main() {
  const workspace = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-mcp-"));
  console.log(`workspace: ${workspace}`);
  const client = new McpClient(workspace);

  try {
    // ── protocol ────────────────────────────────────────────────────────────
    console.log("protocol:");
    const init = await client.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "test-mcp", version: "0" },
    });
    check("initialize returns a result", !!init.result);
    check(
      "initialize echoes a supported protocol version",
      init.result?.protocolVersion === "2025-06-18"
    );
    check(
      "initialize advertises tools and resources",
      !!init.result?.capabilities?.tools && !!init.result?.capabilities?.resources
    );
    check("serverInfo name", init.result?.serverInfo?.name === "rpt-studio");
    client.notify("notifications/initialized");
    const ping = await client.request("ping");
    check("ping returns an empty result", JSON.stringify(ping.result) === "{}");
    const unknown = await client.request("does/not/exist");
    check(
      "unknown method is -32601",
      unknown.error?.code === -32601,
      JSON.stringify(unknown.error)
    );

    const tools = await client.request("tools/list");
    const toolNames = (tools.result?.tools ?? []).map((tool) => tool.name).sort();
    check(
      "tools/list has the eight tools",
      JSON.stringify(toolNames) ===
        JSON.stringify([
          "assisted_import_report",
          "create_report",
          "declare_data_source",
          "import_data_model",
          "modify_report_layout",
          "package_report",
          "render_preview",
          "validate_report",
        ]),
      JSON.stringify(toolNames)
    );
    check(
      "every tool has a JSON Schema input schema",
      (tools.result?.tools ?? []).every(
        (tool) =>
          tool.inputSchema?.type === "object" &&
          typeof tool.description === "string" &&
          tool.description.length > 20
      )
    );

    const resources = await client.request("resources/list");
    const uris = (resources.result?.resources ?? []).map((resource) => resource.uri);
    check("resources/list includes the v2 schema", uris.includes("reports://schema/v2"));
    const templates = await client.request("resources/templates/list");
    check(
      "resources/templates/list includes the node template",
      (templates.result?.resourceTemplates ?? []).some(
        (template) => template.uriTemplate === "reports://{id}/nodes/{nodeId}"
      )
    );

    const schema = await client.read("reports://schema/v2");
    const schemaText = schema.result?.contents?.[0]?.text ?? "";
    check(
      "schema resource is the canonical schema",
      schemaText === fs.readFileSync(schemaPath, "utf8") &&
        JSON.parse(schemaText).properties?.schemaVersion !== undefined
    );

    // ── create_report defaults ─────────────────────────────────────────────
    console.log("create_report:");
    const created = await client.tool("create_report", {
      id: "orders",
      name: "Orders",
    });
    check("create_report succeeds", !created.isError, created.text);
    const createValue = created.value ?? {};
    check("create_report id", createValue.id === "orders");
    check("create_report form is file", createValue.form === "file");
    check(
      "create_report path is <workspace>/<id>/<id>.rpts",
      createValue.path === path.join(workspace, "orders", "orders.rpts").replace(/\\/g, "/")
    );
    const ordersFile = path.join(workspace, "orders", "orders.rpts");
    check("the file form is written", fs.existsSync(ordersFile));
    check(
      "the loss ledger is written beside the manifest",
      fs.existsSync(path.join(workspace, "orders", "loss-ledger.md"))
    );
    const definitionText = fs.readFileSync(ordersFile, "utf8");
    check("create_report returns the canonical definition", createValue.definition === definitionText);
    const createdView = createValue.semanticView ?? {};
    check("semantic view: positioned", createdView.layout === "positioned");
    check("semantic view: A4", createdView.page?.size === "A4");
    check(
      "semantic view: 20 mm margins",
      ["top", "right", "bottom", "left"].every(
        (side) => createdView.page?.margins?.[side] === 20
      )
    );
    check("semantic view: grid 12", createdView.page?.grid?.columns === 12);
    check("semantic view: form file", createdView.form === "file");
    check("semantic view: ledger counters", createdView.ledger?.losses === 0);

    const definitionResource = await client.read("reports://orders/definition");
    check(
      "definition resource is the canonical v2 text",
      definitionResource.result?.contents?.[0]?.text === definitionText
    );
    const viewResource = await client.read("reports://orders/semantic-view");
    const viewText = viewResource.result?.contents?.[0]?.text ?? "{}";
    const viewValue = JSON.parse(viewText);
    check("semantic-view resource is live", viewValue.id === "orders" && Array.isArray(viewValue.outline));
    check("semantic-view resource never stores base64", !viewText.includes("iVBORw0KGgo"));
    const nodeResource = await client.read("reports://orders/nodes/section-1");
    check(
      "node resource returns the node",
      JSON.parse(nodeResource.result?.contents?.[0]?.text ?? "{}").id === "section-1"
    );
    const dangling = await client.read("reports://orders/nodes/nope");
    check(
      "a dangling node id is a JSON-RPC error",
      dangling.error?.code === -32602 && /nope/.test(dangling.error?.message ?? "")
    );

    const duplicate = await client.tool("create_report", { id: "orders" });
    check(
      "create_report refuses an existing id",
      duplicate.isError && /already exists/.test(duplicate.text)
    );

    const flow = await client.tool("create_report", {
      id: "flow-report",
      name: "Flow report",
      layout: "flow",
    });
    check("create_report supports flow documents", !flow.isError, flow.text);
    check(
      "flow documents carry no grid",
      flow.value?.semanticView?.layout === "flow" &&
        flow.value?.semanticView?.page?.grid === undefined
    );

    // ── modify_report_layout ───────────────────────────────────────────────
    console.log("modify_report_layout:");
    const modified = await client.tool("modify_report_layout", {
      id: "orders",
      ops: [
        { op: "insert", block: "Text", parentId: "root", index: 0 },
        {
          op: "setProps",
          id: "n1",
          values: { text: "Invoice", label: "Title", "grid.col": 0, "grid.span": 6 },
        },
        { op: "insert", block: "Field", parentId: "root", index: 1 },
        {
          op: "setProps",
          id: "n2",
          values: { fieldPath: "order.customer", label: "Customer", "grid.col": 6, "grid.span": 6 },
        },
      ],
      setRoot: { "margin.top": 15 },
      patch: { meta: { description: "Sales orders" } },
    });
    check("modify_report_layout succeeds", !modified.isError, modified.text);
    const modifyValue = modified.value ?? {};
    check("modify reports the op count", modifyValue.changed?.ops === 4);
    check("modify reports the patch", modifyValue.changed?.patched === true);
    check("modify keeps the canonical form", modifyValue.form === "file");
    const modifiedView = modifyValue.semanticView ?? {};
    check("patch landed in meta.description", modifiedView.meta?.description === "Sales orders");
    check("setRoot landed in the page margins", modifiedView.page?.margins?.top === 15);
    const inserted = (modifiedView.outline ?? []).find((node) => node.id === "n1");
    check("the inserted node is in the outline", !!inserted);
    check("the op layer minted n1", inserted?.kind === "text" && inserted?.label === "Title");
    check("grid.span derived the frame width (170 mm / 12 × 6)", inserted?.frame?.width === 85);
    check("gridRef is preserved", inserted?.gridRef?.col === 0 && inserted?.gridRef?.span === 6);
    const afterOpsText = fs.readFileSync(ordersFile, "utf8");
    check(
      "the file is the canonical written document",
      afterOpsText === (await client.read("reports://orders/definition")).result?.contents?.[0]?.text
    );

    // A stale frame set through a merge patch is repaired by the Rust core.
    const liveDefinition = JSON.parse(afterOpsText);
    const staleChildren = JSON.parse(JSON.stringify(liveDefinition.document.children));
    const staleNode = staleChildren.find((node) => node.id === "n1");
    staleNode.frame.x = 3;
    staleNode.frame.width = 10;
    const repaired = await client.tool("modify_report_layout", {
      id: "orders",
      patch: { document: { children: staleChildren } },
    });
    check("stale-frame patch succeeds", !repaired.isError, repaired.text);
    check(
      "gridRef wins over the stale frame (one recomputed frame)",
      repaired.value?.changed?.gridFrames === 1,
      JSON.stringify(repaired.value?.changed)
    );
    const repairedNode = (repaired.value?.semanticView?.outline ?? []).find(
      (node) => node.id === "n1"
    );
    check("the repaired frame x is 0", repairedNode?.frame?.x === 0);
    check("the repaired frame width is 85", repairedNode?.frame?.width === 85);

    const beforeInvalid = fs.readFileSync(ordersFile, "utf8");
    const invalidPatch = await client.tool("modify_report_layout", {
      id: "orders",
      patch: { schemaVersion: "3" },
    });
    check(
      "a protected patch returns structured findings",
      invalidPatch.isError && invalidPatch.value?.errors?.[0]?.code === "patch.protected",
      invalidPatch.text
    );
    const invalidOp = await client.tool("modify_report_layout", {
      id: "orders",
      ops: [{ op: "remove", id: "does-not-exist" }],
    });
    check(
      "a failed op returns structured findings",
      invalidOp.isError && invalidOp.value?.errors?.[0]?.code === "op.failed"
    );
    check(
      "failed edits never write the file",
      fs.readFileSync(ordersFile, "utf8") === beforeInvalid
    );

    // ── declare_data_source + validate_report ──────────────────────────────
    console.log("declare_data_source / validate_report:");
    const declared = await client.tool("declare_data_source", {
      id: "orders",
      sourceId: "crm",
      kind: "sql",
      query: "SELECT * FROM orders",
      description: "CRM",
      fields: [
        {
          path: "order.customer",
          type: "string",
          label: "Customer",
          sourceId: "crm",
        },
        {
          path: "order.total",
          type: "number",
          format: { kind: "number", pattern: "#,##0.00" },
        },
      ],
    });
    check("declare_data_source succeeds", !declared.isError, declared.text);
    check("the data source is upserted", declared.value?.dataSources?.[0]?.id === "crm");
    check(
      "the query is documentation only (stored as text)",
      declared.value?.dataSources?.[0]?.query === "SELECT * FROM orders"
    );
    check("both fields are upserted", declared.value?.fields?.length === 2);
    check(
      "the semantic view carries the data sources",
      declared.value?.semanticView?.dataSources?.[0]?.id === "crm"
    );
    const secondDeclare = await client.tool("declare_data_source", {
      id: "orders",
      sourceId: "crm",
      kind: "sql",
      fields: [{ path: "order.customer", label: "Customer name" }],
    });
    check(
      "field upsert preserves untouched members",
      !secondDeclare.isError &&
        secondDeclare.value?.fields?.find((field) => field.path === "order.customer")
          ?.type === "string" &&
        secondDeclare.value?.fields?.find((field) => field.path === "order.customer")
          ?.sourceId === "crm" &&
        secondDeclare.value?.fields?.find((field) => field.path === "order.customer")
          ?.label === "Customer name"
    );

    // PR8: a credential in a declared data source never reaches the response,
    // the written `.rpts` or the definition resource.
    const secretReport = await client.tool("create_report", {
      id: "secret-report",
      name: "Secret report",
    });
    check("the secret fixture report is created", !secretReport.isError, secretReport.text);
    const secretDeclare = await client.tool("declare_data_source", {
      id: "secret-report",
      sourceId: "crm",
      kind: "sql",
      query: "Server=db.internal;Password=hunter2;",
      description: "Authorization: Bearer abc.def-123_456",
    });
    check(
      "declare_data_source response redacts the query",
      !secretDeclare.isError &&
        !secretDeclare.text.includes("hunter2") &&
        secretDeclare.text.includes("[REDACTED]"),
      secretDeclare.text
    );
    const secretFile = fs.readFileSync(
      path.join(workspace, "secret-report", "secret-report.rpts"),
      "utf8"
    );
    check(
      "the .rpts written by MCP carries no secret",
      !secretFile.includes("hunter2") &&
        !secretFile.includes("db.internal") &&
        !secretFile.includes("abc.def-123_456"),
      secretFile.slice(0, 400)
    );
    const secretDefinition = await client.read("reports://secret-report/definition");
    check(
      "the definition resource redacts the secret",
      !JSON.stringify(secretDefinition).includes("hunter2")
    );

    // D019 / DM4: the model tree upserts with the source and the semantic view
    // exposes it; an invalid model is a structured failure and nothing writes.
    const crmModel = {
      version: 1,
      root: {
        name: "crm",
        kind: "array",
        item: {
          name: "row",
          kind: "object",
          children: [
            { name: "customer", kind: "string" },
            { name: "total", kind: "number" },
          ],
        },
      },
    };
    const modeled = await client.tool("declare_data_source", {
      id: "orders",
      sourceId: "crm",
      kind: "sql",
      model: crmModel,
      fields: [
        {
          path: "crm.customer",
          type: "string",
          sourceId: "crm",
          modelPath: "crm.customer",
        },
        {
          path: "crm.total",
          type: "number",
          sourceId: "crm",
          modelPath: "crm.total",
        },
      ],
    });
    check("declare_data_source carries the model", !modeled.isError, modeled.text);
    check(
      "the model upserts with the source",
      modeled.value?.dataSources?.find((source) => source.id === "crm")?.model
        ?.root?.name === "crm"
    );
    check(
      "the semantic view exposes the model",
      modeled.value?.semanticView?.dataSources?.find((source) => source.id === "crm")
        ?.model?.root?.name === "crm"
    );
    const badModel = await client.tool("declare_data_source", {
      id: "orders",
      sourceId: "crm",
      kind: "sql",
      model: { version: 1, root: { name: "crm", kind: "array" } },
    });
    check(
      "an invalid model is rejected with structured findings",
      badModel.isError &&
        Array.isArray(badModel.value?.errors) &&
        badModel.value.errors.length > 0,
      badModel.text
    );

    // import_data_model: CSV text → model + projected fields + sample.
    const importedModel = await client.tool("import_data_model", {
      id: "orders",
      sourceId: "csvOrders",
      format: "csv",
      content: "name,qty\nA,1\nB,2\n",
    });
    check("import_data_model succeeds", !importedModel.isError, importedModel.text);
    const csvSource = importedModel.value?.dataSources?.find(
      (source) => source.id === "csvOrders"
    );
    check(
      "the CSV model root is the array data",
      csvSource?.model?.root?.name === "data" &&
        csvSource.model.root.kind === "array"
    );
    check(
      "the CSV model carries the typed columns",
      csvSource?.model?.root?.item?.children?.length === 2 &&
        csvSource.model.root.item.children[1].name === "qty" &&
        csvSource.model.root.item.children[1].kind === "number"
    );
    check(
      "import_data_model projects the model leaves into fields",
      importedModel.value?.fields?.some(
        (field) =>
          field.path === "data.qty" &&
          field.type === "number" &&
          field.sourceId === "csvOrders" &&
          field.modelPath === "data.qty"
      ),
      JSON.stringify(importedModel.value?.fields)
    );
    check(
      "import_data_model returns the deterministic sample",
      Array.isArray(importedModel.value?.sample?.data) &&
        importedModel.value.sample.data.length === 2 &&
        importedModel.value.sample.data[0].qty === 1
    );
    check(
      "the semantic view exposes the imported model",
      importedModel.value?.semanticView?.dataSources?.find(
        (source) => source.id === "csvOrders"
      )?.model?.root?.name === "data"
    );
    const base64Model = await client.tool("import_data_model", {
      id: "orders",
      sourceId: "base64Orders",
      format: "tsv",
      contentBase64: Buffer.from("id\tamount\n1\t2\n").toString("base64"),
      declareFields: false,
    });
    check("base64 content imports", !base64Model.isError, base64Model.text);
    check(
      "declareFields:false leaves fields[] untouched",
      !base64Model.value?.fields?.some(
        (field) => field.sourceId === "base64Orders"
      )
    );
    const bothContent = await client.tool("import_data_model", {
      id: "orders",
      sourceId: "both",
      format: "csv",
      content: "a\n1\n",
      contentBase64: "YQoxCg==",
    });
    check("exactly one content field is required", bothContent.isError);
    const badFormat = await client.tool("import_data_model", {
      id: "orders",
      sourceId: "yaml",
      format: "yaml",
      content: "a: 1",
    });
    check(
      "an unknown model format is rejected",
      badFormat.isError && badFormat.value?.errors?.[0]?.code === "params.invalid"
    );

    const valid = await client.tool("validate_report", { id: "orders" });
    check("validate_report by id is ok", valid.value?.ok === true, valid.text);
    check("validate_report returns arrays", Array.isArray(valid.value?.errors) && Array.isArray(valid.value?.warnings));

    const invalidDefinition = {
      schemaVersion: "2",
      layout: "positioned",
      meta: { name: "Bad" },
      pageSetup: {
        size: "A4",
        margins: { top: 10, right: 10, bottom: 10, left: 10 },
      },
      fields: [],
      document: {
        id: "root",
        kind: "section",
        frame: { x: 0, y: 0, width: 190, height: 277 },
        children: [
          {
            id: "f1",
            kind: "field",
            frame: { x: 0, y: 0, width: 40, height: 10 },
            data: { fieldPath: "" },
          },
        ],
      },
    };
    const invalid = await client.tool("validate_report", {
      definition: invalidDefinition,
    });
    check("validate_report returns findings for an invalid definition", invalid.value?.ok === false);
    check(
      "the findings are structured (code/path/message)",
      invalid.value?.errors?.some(
        (finding) =>
          typeof finding.code === "string" &&
          typeof finding.message === "string" &&
          typeof finding.path === "string"
      ),
      JSON.stringify(invalid.value?.errors)
    );

    // An invalid file on disk must surface its findings by id (the reader must
    // not turn the validation report into a transport error).
    const brokenDir = path.join(workspace, "broken-report");
    fs.mkdirSync(brokenDir, { recursive: true });
    fs.writeFileSync(
      path.join(brokenDir, "broken-report.rpts"),
      JSON.stringify(invalidDefinition, null, 2) + "\n"
    );
    const brokenById = await client.tool("validate_report", { id: "broken-report" });
    check(
      "validate_report by id surfaces an invalid file's findings",
      brokenById.value?.ok === false &&
        brokenById.value?.errors?.some(
          (finding) => finding.code === "node.data-field-path"
        ),
      brokenById.text
    );
    fs.rmSync(brokenDir, { recursive: true, force: true });

    // ── render_preview ─────────────────────────────────────────────────────
    console.log("render_preview:");
    const rendered = await client.tool("render_preview", { id: "orders" });
    check("render_preview succeeds", !rendered.isError, rendered.text);
    check(
      "the HTML carries the report title text",
      (rendered.value?.html ?? "").includes("Invoice")
    );
    check("render_preview returns warnings", Array.isArray(rendered.value?.warnings));
    const renderedData = await client.tool("render_preview", {
      id: "orders",
      data: { order: { customer: "Ada", total: 42 } },
    });
    check("render_preview accepts inline data", !renderedData.isError);
    check(
      "inline data resolves the declared field",
      (renderedData.value?.html ?? "").includes("Ada"),
      renderedData.text
    );

    // ── package_report ─────────────────────────────────────────────────────
    console.log("package_report:");
    const packaged = await client.tool("package_report", { id: "orders" });
    check("package_report succeeds", !packaged.isError, packaged.text);
    const artifactPath = path.join(workspace, "export", "mcp", "orders.rptz");
    check(
      "the artifact lands in export/mcp",
      packaged.value?.path === artifactPath.replace(/\\/g, "/")
    );
    check("the artifact exists", fs.existsSync(artifactPath));
    const artifactBytes = fs.readFileSync(artifactPath);
    check("the artifact size matches", packaged.value?.size === artifactBytes.length);
    check(
      "the artifact sha256 matches",
      packaged.value?.sha256 ===
        require("crypto").createHash("sha256").update(artifactBytes).digest("hex")
    );
    check("the artifactUri points at the resource", packaged.value?.artifactUri === "reports://orders/artifact");
    check("the artifact probes as a container", wasm.probe_container(artifactBytes) === true);
    const artifactEntries = JSON.parse(wasm.unpack_container(artifactBytes));
    check(
      "the ledger is never packed",
      !artifactEntries.some((entry) => entry.name === "loss-ledger.md")
    );
    check(
      "the manifest is entry 0",
      artifactEntries[0]?.name === "report.rpts" &&
        Buffer.from(artifactEntries[0].dataBase64, "base64").toString("utf8") ===
          fs.readFileSync(ordersFile, "utf8")
    );
    const artifactResource = await client.read("reports://orders/artifact");
    const blob = artifactResource.result?.contents?.[0]?.blob ?? "";
    check(
      "the artifact resource decodes to the same bytes",
      Buffer.from(blob, "base64").equals(artifactBytes)
    );
    check(
      "package_report never creates a second canonical form",
      !fs.existsSync(path.join(workspace, "orders", "orders.rptz"))
    );

    // ── container form ─────────────────────────────────────────────────────
    console.log("container form:");
    const containerCreated = await client.tool("create_report", {
      id: "container-report",
      name: "Container Report",
    });
    check("container seed created", !containerCreated.isError, containerCreated.text);
    const containerSeedFile = path.join(
      workspace,
      "container-report",
      "container-report.rpts"
    );
    const containerSeed = JSON.parse(fs.readFileSync(containerSeedFile, "utf8"));
    containerSeed.document.children.push({
      id: "logo",
      kind: "image",
      label: "Logo",
      image: { source: "assets/logo.png", fit: "contain" },
      frame: { x: 0, y: 0, width: 40, height: 20 },
    });
    const containerManifest = wasm.write_report(JSON.stringify(containerSeed));
    const containerFolder = path.join(workspace, "container-report.rpts");
    fs.mkdirSync(path.join(containerFolder, "assets"), { recursive: true });
    fs.writeFileSync(path.join(containerFolder, "container-report.rpts"), containerManifest);
    fs.writeFileSync(path.join(containerFolder, "assets", "logo.png"), PNG_BYTES);
    fs.rmSync(path.join(workspace, "container-report"), { recursive: true, force: true });

    const containerValid = await client.tool("validate_report", { id: "container-report" });
    check("the container reportset validates", containerValid.value?.ok === true, containerValid.text);
    const containerModified = await client.tool("modify_report_layout", {
      id: "container-report",
      patch: { meta: { description: "Container edit" } },
    });
    check("container modify succeeds", !containerModified.isError, containerModified.text);
    check("container form is reported", containerModified.value?.form === "container");
    check(
      "container modify writes the manifest in the folder",
      containerModified.value?.path ===
        path.join(containerFolder, "container-report.rpts").replace(/\\/g, "/")
    );
    const containerAfter = fs.readFileSync(
      path.join(containerFolder, "container-report.rpts"),
      "utf8"
    );
    check("container manifest stays v2", JSON.parse(containerAfter).schemaVersion === "2");
    check(
      "container manifest keeps the external image reference",
      containerAfter.includes('"assets/logo.png"')
    );
    check(
      "container modify never creates a .rptz",
      !fs.existsSync(path.join(workspace, "container-report.rptz"))
    );
    const containerRendered = await client.tool("render_preview", { id: "container-report" });
    check("container render succeeds", !containerRendered.isError, containerRendered.text);
    check(
      "container assets resolve (no missingAsset)",
      !(containerRendered.value?.warnings ?? []).some(
        (warning) => warning.code === "missingAsset"
      ),
      JSON.stringify(containerRendered.value?.warnings)
    );
    const containerView = containerModified.value?.semanticView ?? {};
    check(
      "container semantic view reports the image as a path",
      (containerView.outline ?? []).some(
        (node) => node.id === "logo" && node.image?.source === "path"
      )
    );

    // ── sealed form ────────────────────────────────────────────────────────
    console.log("sealed form:");
    const sealedCreated = await client.tool("create_report", {
      id: "sealed-report",
      name: "Sealed Report",
    });
    check("sealed seed created", !sealedCreated.isError, sealedCreated.text);
    const sealedSeedFile = path.join(workspace, "sealed-report", "sealed-report.rpts");
    const sealedManifest = fs.readFileSync(sealedSeedFile, "utf8");
    const sealedBytes = wasm.pack_reportset(sealedManifest, "{}");
    const sealedPath = path.join(workspace, "sealed-report", "sealed-report.rptz");
    fs.writeFileSync(sealedPath, sealedBytes);
    fs.rmSync(sealedSeedFile, { force: true });

    const sealedValid = await client.tool("validate_report", { id: "sealed-report" });
    check("the sealed reportset validates", sealedValid.value?.ok === true, sealedValid.text);
    const sealedModified = await client.tool("modify_report_layout", {
      id: "sealed-report",
      patch: { meta: { description: "Sealed edit" } },
    });
    check("sealed modify succeeds", !sealedModified.isError, sealedModified.text);
    check("sealed form is reported", sealedModified.value?.form === "sealed");
    check(
      "sealed modify writes the .rptz",
      sealedModified.value?.path === sealedPath.replace(/\\/g, "/")
    );
    check(
      "sealed modify leaves no unpacked .rpts behind",
      !fs.existsSync(sealedSeedFile)
    );
    const sealedAfter = fs.readFileSync(sealedPath);
    check("the sealed file still probes", wasm.probe_container(sealedAfter) === true);
    const sealedLoaded = JSON.parse(wasm.load_bytes(sealedAfter));
    check(
      "the sealed manifest carries the edit",
      sealedLoaded.manifest.includes("Sealed edit")
    );
    const sealedRendered = await client.tool("render_preview", { id: "sealed-report" });
    check("sealed render succeeds", !sealedRendered.isError, sealedRendered.text);
    check(
      "sealed render uses the embedded manifest",
      (sealedRendered.value?.html ?? "").includes("Sealed Report")
    );
    const sealedPackaged = await client.tool("package_report", { id: "sealed-report" });
    check("sealed package succeeds", !sealedPackaged.isError, sealedPackaged.text);
    const sealedArtifact = fs.readFileSync(
      path.join(workspace, "export", "mcp", "sealed-report.rptz")
    );
    check(
      "the sealed artifact is the sealed file bytes",
      sealedArtifact.equals(sealedAfter)
    );

    // ── ambiguity ──────────────────────────────────────────────────────────
    console.log("ambiguity:");
    const ambiguousCreated = await client.tool("create_report", {
      id: "ambiguous-report",
    });
    check("ambiguous seed created", !ambiguousCreated.isError, ambiguousCreated.text);
    const ambiguousSeedFile = path.join(
      workspace,
      "ambiguous-report",
      "ambiguous-report.rpts"
    );
    const ambiguousSealed = path.join(
      workspace,
      "ambiguous-report",
      "ambiguous-report.rptz"
    );
    fs.writeFileSync(
      ambiguousSealed,
      wasm.pack_reportset(fs.readFileSync(ambiguousSeedFile, "utf8"), "{}")
    );
    const ambiguousTool = await client.tool("validate_report", {
      id: "ambiguous-report",
    });
    check(
      "a tool call fails loudly on ambiguity",
      ambiguousTool.isError &&
        /two forms/.test(ambiguousTool.text) &&
        ambiguousTool.text.includes("ambiguous-report.rpts") &&
        ambiguousTool.text.includes("ambiguous-report.rptz"),
      ambiguousTool.text
    );
    const ambiguousResource = await client.read(
      "reports://ambiguous-report/definition"
    );
    check(
      "a resource read fails loudly on ambiguity",
      ambiguousResource.error?.code === -32602 &&
        /two forms/.test(ambiguousResource.error?.message ?? "") &&
        ambiguousResource.error.message.includes("ambiguous-report.rptz")
    );

    // ── legacy form (read-only, promoted on save) ──────────────────────────
    console.log("legacy form:");
    const legacyDir = path.join(workspace, "legacy-report");
    fs.mkdirSync(legacyDir, { recursive: true });
    fs.copyFileSync(
      path.join(extRoot, "..", "samples", "blank", "report.rpts"),
      path.join(legacyDir, "report.rpts")
    );
    const legacyValid = await client.tool("validate_report", { id: "legacy-report" });
    check("the legacy reportset validates", legacyValid.value?.ok === true, legacyValid.text);
    const legacyModified = await client.tool("modify_report_layout", {
      id: "legacy-report",
      patch: { meta: { description: "Legacy edit" } },
    });
    check("legacy modify succeeds", !legacyModified.isError, legacyModified.text);
    check(
      "legacy save promotes to the file form",
      legacyModified.value?.form === "file" &&
        legacyModified.value?.path ===
          path.join(legacyDir, "legacy-report.rpts").replace(/\\/g, "/")
    );
    check(
      "the legacy file is never overwritten",
      fs.readFileSync(path.join(legacyDir, "report.rpts"), "utf8").includes('"schemaVersion": "0"')
    );
    check(
      "the promoted file is v2",
      JSON.parse(fs.readFileSync(path.join(legacyDir, "legacy-report.rpts"), "utf8"))
        .schemaVersion === "2"
    );

    // ── one canonical form ─────────────────────────────────────────────────
    console.log("assisted_import_report:");
    const legacySourceDir = path.join(workspace, "legacy-sources");
    fs.mkdirSync(legacySourceDir, { recursive: true });
    fs.copyFileSync(
      path.join(extRoot, "..", "samples", "rdl", "order-summary.rdl"),
      path.join(legacySourceDir, "order-summary.rdl")
    );
    const assisted = await client.tool("assisted_import_report", {
      sourcePath: "legacy-sources/order-summary.rdl",
      id: "assisted-rdl",
      provider: "heuristic",
    });
    check("assisted_import_report succeeds", !assisted.isError, assisted.text);
    check(
      "assisted import writes the file form and audit files",
      fs.existsSync(path.join(workspace, "assisted-rdl", "assisted-rdl.rpts")) &&
        fs.existsSync(path.join(workspace, "assisted-rdl", "loss-ledger.md")) &&
        fs.existsSync(path.join(workspace, "assisted-rdl", "ai-import-report.json")) &&
        !fs.existsSync(path.join(workspace, "assisted-rdl", "assisted-rdl.rptz"))
    );
    const assistedValid = await client.tool("validate_report", { id: "assisted-rdl" });
    check("the assisted reportset validates", assistedValid.value?.ok === true, assistedValid.text);
    const assistedAgain = await client.tool("assisted_import_report", {
      sourcePath: "legacy-sources/order-summary.rdl",
      id: "assisted-rdl",
      provider: "heuristic",
    });
    check(
      "assisted import refuses to overwrite by default",
      assistedAgain.isError && /already exists/.test(assistedAgain.text),
      assistedAgain.text
    );
    const assistedEscape = await client.tool("assisted_import_report", {
      sourcePath: "../outside.rpt",
      id: "outside",
    });
    check(
      "assisted import rejects paths outside the workspace",
      assistedEscape.isError && /inside the workspace/.test(assistedEscape.text),
      assistedEscape.text
    );

    console.log("one canonical form:");
    check(
      "file form: no .rptz beside the file form",
      !fs.existsSync(path.join(workspace, "orders", "orders.rptz"))
    );
    check(
      "container form: no sibling .rptz",
      !fs.existsSync(path.join(workspace, "container-report.rptz"))
    );
    check(
      "sealed form: no .rpts beside the sealed file",
      !fs.existsSync(sealedSeedFile)
    );
    check(
      "export artifacts are outside the reportset folders",
      fs.existsSync(path.join(workspace, "export", "mcp", "orders.rptz"))
    );
  } finally {
    await client.close();
    if (failures > 0) {
      console.error("\nserver stderr:");
      console.error(client.stderr);
    }
    fs.rmSync(workspace, { recursive: true, force: true });
  }

  if (failures > 0) {
    console.error(`\n${failures} MCP test(s) failed`);
    process.exit(1);
  }
  console.log("\nall MCP tests passed");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
