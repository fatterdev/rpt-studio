// Block/props copy gate (D017 / WP31 content pass): every block, field, help
// line and select option has Italian copy; English remains the default.
import esbuild from "esbuild";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-block-copy-"));

function load(entry, name) {
  const outfile = path.join(tmp, `${name}.cjs`);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile,
    logLevel: "silent",
  });
  return import(url.pathToFileURL(outfile).href);
}

const blocks = await load("src/blocks.ts", "blocks");
const copy = await load("src/blockCopy.ts", "blockCopy");

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
};

const types = Object.keys(blocks.BLOCKS);
check("all block types are present", types.length === 11, types.join(","));
check(
  "every block has an Italian label and detail",
  types.every((type) => {
    const entry = copy.BLOCK_COPY_IT[type];
    return entry?.label?.trim() && entry?.detail?.trim();
  })
);

let fields = 0;
let options = 0;
const missing = [];
for (const type of types) {
  const english = blocks.BLOCKS[type];
  const italian = copy.BLOCK_COPY_IT[type];
  for (const [name, field] of Object.entries(english.fields)) {
    fields++;
    const entry = italian?.fields?.[name];
    if (!entry?.label?.trim() || !entry?.help?.trim()) {
      missing.push(`${type}.${name}`);
      continue;
    }
    if (field.options) {
      options += field.options.length;
      for (const option of field.options) {
        if (!entry.options?.[option.value]?.trim()) {
          missing.push(`${type}.${name}.${option.value}`);
        }
      }
    }
  }
}
check("every field has Italian label + help", missing.length === 0, missing.slice(0, 12).join(", "));
check("fields and options are non-trivial", fields >= 60 && options >= 10, `${fields} fields, ${options} options`);

check("English stays the source of truth", copy.blockLabel("Field", "en") === blocks.BLOCKS.Field.label);
check("Italian block label", copy.blockLabel("Field", "it") === "Campo");
check("Italian block detail is translated", copy.blockDetail("Field", "it") !== blocks.BLOCKS.Field.detail);
check("unknown block falls back to the type", copy.blockLabel("Nope", "it") === "Nope");

const englishFields = blocks.BLOCKS.Chart.fields;
const italianFields = copy.localizeFieldDefs("Chart", englishFields, "it");
check("localize keeps every field key", Object.keys(italianFields).join(",") === Object.keys(englishFields).join(","));
check("localize translates labels", italianFields.kind.label !== englishFields.kind.label);
check("localize translates help", italianFields.kind.help !== englishFields.kind.help);
check(
  "localize translates option labels but keeps values",
  italianFields.kind.options.map((option) => option.value).join(",") ===
    englishFields.kind.options.map((option) => option.value).join(",") &&
    italianFields.kind.options[0].label !== englishFields.kind.options[0].label
);
check("localize is identity in English", copy.localizeFieldDefs("Chart", englishFields, "en").kind.label === englishFields.kind.label);
check("section labels are Italian", copy.propsSectionLabel("pagination", "it") === "Impaginazione");
check("section labels are English by default", copy.propsSectionLabel("pagination", "en") === "Pagination");

check(
  "every Props section has Italian copy",
  ["content", "data", "pagination", "appearance", "advanced"].every((section) =>
    Boolean(copy.PROPS_SECTION_COPY_IT[section]?.trim())
  )
);

if (copy.PAGE_COPY_IT) {
  const pageKeys = Object.keys(blocks.PAGE_BLOCK.fields);
  check(
    "Page fields have Italian copy",
    pageKeys.every((key) => copy.PAGE_COPY_IT.fields?.[key]?.label?.trim() && copy.PAGE_COPY_IT.fields?.[key]?.help?.trim())
  );
  check("Page label is Italian", copy.pageLabel?.("it") === "Pagina");
  const localizedPage = copy.localizePageFields?.(blocks.PAGE_BLOCK.fields, "it");
  check("Page fields localize", localizedPage?.size?.label !== blocks.PAGE_BLOCK.fields.size.label);
}

console.log(failed === 0 ? "\nBLOCK COPY GREEN" : `\nBLOCK COPY: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
