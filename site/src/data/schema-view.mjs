// Renders the IR JSON Schema (docs/formats/ir-schema-v2.json) as readable HTML
// for /api/schema/ir/. The schema is the source of truth: every label, type,
// constraint and description below comes from the JSON — nothing is invented,
// and an unknown keyword degrades to a plain type name instead of being hidden.

function escapeHtml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function defId(ref) {
  return String(ref).replace(/^#\/\$defs\//, "").replace(/[^A-Za-z0-9_-]/g, "-");
}

function refLabel(ref) {
  return String(ref).replace(/^#\/\$defs\//, "");
}

/** A short, human type label for one schema node. */
function typeLabel(schema, depth = 0) {
  if (!schema || typeof schema !== "object") return "any";
  if (schema.$ref) {
    const label = refLabel(schema.$ref);
    return `<a href="#def-${escapeHtml(defId(schema.$ref))}">${escapeHtml(label)}</a>`;
  }
  if (schema.const !== undefined) return `<code>${escapeHtml(JSON.stringify(schema.const))}</code>`;
  if (Array.isArray(schema.enum)) {
    return schema.enum.map((value) => `<code>${escapeHtml(JSON.stringify(value))}</code>`).join(" | ");
  }
  if (Array.isArray(schema.oneOf)) {
    return schema.oneOf.map((child) => typeLabel(child, depth + 1)).join(" | ");
  }
  if (Array.isArray(schema.anyOf)) {
    return schema.anyOf.map((child) => typeLabel(child, depth + 1)).join(" | ");
  }
  if (schema.type === "array") {
    return `array of ${typeLabel(schema.items, depth + 1)}`;
  }
  if (schema.type === "object" && schema.properties) return "object";
  if (schema.type) return escapeHtml(schema.type);
  return "any";
}

/** The constraints worth showing next to a type (bounded, deterministic). */
function constraints(schema) {
  if (!schema || typeof schema !== "object") return [];
  const parts = [];
  if (schema.minimum !== undefined) parts.push(`min ${schema.minimum}`);
  if (schema.maximum !== undefined) parts.push(`max ${schema.maximum}`);
  if (schema.minItems !== undefined) parts.push(`minItems ${schema.minItems}`);
  if (schema.maxItems !== undefined) parts.push(`maxItems ${schema.maxItems}`);
  if (schema.pattern !== undefined) parts.push(`pattern ${schema.pattern}`);
  if (schema.default !== undefined) parts.push(`default ${JSON.stringify(schema.default)}`);
  if (schema.additionalProperties === false) parts.push("no additional properties");
  return parts;
}

function description(schema) {
  if (!schema || typeof schema !== "object" || !schema.description) return "";
  const text = String(schema.description).replace(/\s+/g, " ").trim();
  return text.length > 420 ? `${text.slice(0, 417).trimEnd()}...` : text;
}

function nestedObject(schema) {
  if (!schema || typeof schema !== "object") return null;
  if (schema.properties) return schema;
  if (schema.type === "array" && schema.items?.properties) return schema.items;
  if (Array.isArray(schema.oneOf)) {
    return schema.oneOf.find((child) => child?.properties) ?? null;
  }
  return null;
}

/** One table for an object schema; nested objects become <details> blocks. */
function renderObjectTable(schema, depth = 0) {
  const properties = schema.properties ?? {};
  const required = new Set(Array.isArray(schema.required) ? schema.required : []);
  const names = Object.keys(properties);
  if (names.length === 0) return "";

  const rows = names.map((name) => {
    const property = properties[name] ?? {};
    const bits = [];
    const label = description(property);
    if (label) bits.push(`<p>${escapeHtml(label)}</p>`);
    const extra = constraints(property);
    if (extra.length > 0) {
      bits.push(
        `<p class="schema-constraints">${extra.map((item) => `<code>${escapeHtml(item)}</code>`).join(" ")}</p>`
      );
    }

    const nested = depth < 2 ? nestedObject(property) : null;
    if (nested) {
      bits.push(
        `<details><summary>Show properties</summary>${renderObjectTable(nested, depth + 1)}</details>`
      );
    }

    return [
      "      <tr>",
      `        <th scope="row"><code>${escapeHtml(name)}</code>${
        required.has(name) ? ' <span class="schema-required">required</span>' : ""
      }</th>`,
      `        <td>${typeLabel(property)}</td>`,
      `        <td>${bits.join("") || "—"}</td>`,
      "      </tr>",
    ].join("\n");
  });

  return [
    '<table class="schema-table">',
    "  <thead>",
    '    <tr><th scope="col">Property</th><th scope="col">Type</th><th scope="col">Description</th></tr>',
    "  </thead>",
    "  <tbody>",
    ...rows,
    "  </tbody>",
    "</table>",
  ].join("\n");
}

/**
 * The full page body: a summary, the top-level table and one section per
 * `$defs` entry. Returns an HTML string for `set:html` (all values escaped).
 */
export function renderSchema(schema) {
  const blocks = [];

  const required = Array.isArray(schema.required) ? schema.required : [];
  const topLevel = Object.keys(schema.properties ?? {});
  blocks.push(
    `<dl class="schema-facts">` +
      `<dt>Schema</dt><dd><code>${escapeHtml(schema.$id ?? "")}</code></dd>` +
      `<dt>Top-level properties</dt><dd>${topLevel.length}</dd>` +
      `<dt>Required</dt><dd>${
        required.length > 0
          ? required.map((name) => `<code>${escapeHtml(name)}</code>`).join(", ")
          : "none"
      }</dd>` +
      `<dt>Definitions</dt><dd>${Object.keys(schema.$defs ?? {}).length}</dd>` +
      `</dl>`
  );

  blocks.push("<h2 id=\"top-level\">Top-level properties</h2>");
  blocks.push(renderObjectTable(schema));

  const defs = schema.$defs ?? {};
  const names = Object.keys(defs);
  if (names.length > 0) {
    blocks.push('<h2 id="definitions">Definitions</h2>');
    for (const name of names) {
      const definition = defs[name] ?? {};
      const label = definition.title ? `${name} — ${definition.title}` : name;
      blocks.push(
        `<section class="schema-def" id="def-${escapeHtml(defId(`#/$defs/${name}`))}">` +
          `<h3><code>${escapeHtml(label)}</code></h3>` +
          (definition.description
            ? `<p>${escapeHtml(description(definition))}</p>`
            : "") +
          (definition.properties ? renderObjectTable(definition) : `<p>${typeLabel(definition)}</p>`) +
          `</section>`
      );
    }
  }

  return blocks.join("\n");
}
