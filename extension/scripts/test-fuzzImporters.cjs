// PR11 bounded fuzz for the importers, the neutral data-model parsers and the
// `.rptz` container decoder, through the vendored wasm facades (the exact
// production boundary). PR7 wires this bounded run into CI.
//
// Deterministic: a fixed-seed xorshift PRNG and a fixed mutation schedule make
// every run reproducible. Assertions:
// - no crash and no untyped failure (every thrown import error carries a
//   documented `import.|decode.|style.` code; every model error a documented
//   `code at path:` shape);
// - a successful import is a v2 document whose ledger ids exist in
//   `docs/LOSS-MAP.md` (D018: Open is a defect with an id, never a silent row);
// - the container decoder rejects every malformed/zip-bomb shape with a typed
//   message and bounded memory/time.
//
// Iteration counts are constants; the whole run stays well under the time and
// memory ceilings printed at the end.
const fs = require("fs");
const os = require("os");
const path = require("path");
const crypto = require("crypto");

const extRoot = path.resolve(__dirname, "..");
const repoRoot = path.resolve(extRoot, "..");
const esbuild = require(path.join(extRoot, "node_modules", "esbuild"));
const irBundle = path.join(os.tmpdir(), "rpt-pr11-fuzz-ir.js");
esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "ir.ts")],
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: irBundle,
  logLevel: "silent",
});
const irMod = require(irBundle);
const wasm = require(path.join(extRoot, "vendor", "rpt-import", "rpt-import.js"));
const runtime = require(path.join(extRoot, "vendor", "rpt-runtime", "rpt-runtime.js"));

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};

// ── deterministic PRNG (32-bit xorshift) ─────────────────────────────────────
class Rng {
  constructor(seed) {
    this.state = seed >>> 0 || 1;
  }
  next() {
    let x = this.state;
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    this.state = x >>> 0;
    return this.state;
  }
  below(bound) {
    return bound > 0 ? this.next() % bound : 0;
  }
  byte() {
    return (this.next() >>> 24) & 0xff;
  }
}

// ── the LOSS-MAP catalog (the id set an Open row may name) ───────────────────
const catalog = new Set(
  (fs.readFileSync(path.join(repoRoot, "docs", "LOSS-MAP.md"), "utf8")).match(
    /loss\.[a-z0-9.-]+/g
  ) ?? []
);
check("the LOSS-MAP catalog is loaded", catalog.size > 10, `${catalog.size} ids`);

// ── importers ────────────────────────────────────────────────────────────────
const IMPORTERS = [
  { id: "crystal", probe: "probe", import: "import_report" },
  { id: "rdl", probe: "probe_rdl", import: "import_rdl" },
  { id: "jrxml", probe: "probe_jrxml", import: "import_jrxml" },
  { id: "birt", probe: "probe_birt", import: "import_birt" },
  { id: "frx", probe: "probe_frx", import: "import_frx" },
  { id: "mrt", probe: "probe_mrt", import: "import_mrt" },
  { id: "repx", probe: "probe_repx", import: "import_repx" },
];

const SEEDS = [
  ["birt", "birt/order-summary.rptdesign"],
  ["frx", "frx/order-summary.frx"],
  ["jrxml", "jrxml/order-summary.jrxml"],
  ["mrt", "mrt/order-summary.mrt"],
  ["mrt-json", "mrt/order-summary-json.mrt"],
  ["rdl", "rdl/order-summary.rdl"],
  ["repx", "repx/employee-list.repx"],
];

function readSeed(relative) {
  return new Uint8Array(fs.readFileSync(path.join(repoRoot, "samples", relative)));
}

const IMPORT_ERROR = /^(import|decode|style)\.[a-z0-9.-]+ \(/;
const MODEL_ERROR = /^(model|csv|json|jsonSample|jsonSchema|xml|xsd|dataset|input)\.[a-zA-Z0-9]+ at /;

function thrownText(err) {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return String(err);
}

function checkImport(label, importer, bytes) {
  let probeJson;
  try {
    probeJson = JSON.parse(wasm[importer.probe](bytes));
  } catch (err) {
    check(`${label}/${importer.id}: probe throws a string, not a crash`, false, thrownText(err));
    return;
  }
  if (typeof probeJson.isReport !== "boolean") {
    check(`${label}/${importer.id}: probe shape`, false, JSON.stringify(probeJson));
    return;
  }
  let imported;
  try {
    imported = JSON.parse(wasm[importer.import](bytes, `fuzz/${importer.id}`));
  } catch (err) {
    const text = thrownText(err);
    if (!IMPORT_ERROR.test(text)) {
      check(
        `${label}/${importer.id}: the failure is typed`,
        false,
        text.slice(0, 160)
      );
    }
    return;
  }
  const ir = imported.ir;
  if (!ir || ir.schemaVersion !== "2") {
    check(`${label}/${importer.id}: a successful import is v2`, false);
    return;
  }
  for (const loss of ir.losses ?? []) {
    if (!catalog.has(loss.catalogId)) {
      check(`${label}/${importer.id}: uncatalogued ledger id`, false, loss.catalogId);
      return;
    }
    if (!["closed", "outOfScope", "open"].includes(loss.status)) {
      check(`${label}/${importer.id}: unknown ledger status`, false, loss.status);
      return;
    }
    if (loss.status === "open" && !loss.message) {
      check(`${label}/${importer.id}: silent Open row`, false, loss.catalogId);
      return;
    }
  }
}

function mutations(seed, rng) {
  const out = [];
  const stride = Math.max(1, Math.floor(seed.length / 24));
  for (let len = 0; len <= Math.min(seed.length, 32); len++) {
    out.push(seed.slice(0, len));
  }
  for (let offset = 0; offset < seed.length; offset += stride) {
    for (const bit of [0, 3, 7]) {
      const copy = Uint8Array.from(seed);
      copy[offset] ^= 1 << bit;
      out.push(copy);
    }
    for (const value of [0x00, 0xff]) {
      const copy = Uint8Array.from(seed);
      copy[offset] = value;
      out.push(copy);
    }
  }
  for (let index = 0; index < 16; index++) {
    const copy = Uint8Array.from(seed);
    for (let op = 0; op < 1 + rng.below(5); op++) {
      if (copy.length === 0) break;
      const offset = rng.below(copy.length);
      if (rng.below(2) === 0) {
        copy[offset] ^= 1 << rng.below(8);
      } else {
        copy[offset] = rng.byte();
      }
    }
    out.push(copy);
  }
  return out;
}

function fuzzImporters() {
  console.log("\nimporters:");
  const rng = new Rng(0x1357_9bdf);
  let inputs = 0;
  for (const [name, relative] of SEEDS) {
    const seed = readSeed(relative);
    for (const [index, mutated] of mutations(seed, rng).entries()) {
      for (const importer of IMPORTERS) {
        checkImport(`${name}/mutation-${index}`, importer, mutated);
      }
      inputs += 1;
    }
  }
  // Pure noise, every length class.
  for (let index = 0; index < 40; index++) {
    const len = rng.below(512);
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) bytes[i] = rng.byte();
    for (const importer of IMPORTERS) {
      checkImport(`noise-${index}`, importer, bytes);
    }
    inputs += 1;
  }
  // The deep-nesting shape: the pre-parse guard (PR11) makes it typed.
  const deep = new TextEncoder().encode(`${"<n>".repeat(300)}x${"</n>".repeat(300)}`);
  for (const importer of IMPORTERS) {
    if (importer.id === "crystal") continue;
    let text;
    try {
      wasm[importer.import](deep, "fuzz/deep");
      text = "";
    } catch (err) {
      text = thrownText(err);
    }
    check(
      `deep nesting is typed (${importer.id})`,
      text.startsWith("decode.depth-exceeded"),
      text.slice(0, 120)
    );
  }
  check("importer inputs", inputs > 300, `${inputs} inputs × ${IMPORTERS.length} importers`);
}

// ── neutral data models (huge CSV/XML/JSON) ─────────────────────────────────
function checkModel(label, format, bytes) {
  let json;
  try {
    json = wasm.import_data_model(format, bytes);
  } catch (err) {
    const text = thrownText(err);
    if (!MODEL_ERROR.test(text)) {
      check(`${label}/${format}: the failure is typed`, false, text.slice(0, 160));
    }
    return;
  }
  const model = JSON.parse(json);
  if (model.version !== 1) {
    check(`${label}/${format}: a successful model is version 1`, false);
  }
}

function fuzzModels() {
  console.log("\ndata models:");
  const rng = new Rng(0x2468_ace0);
  const seeds = [
    ["csv", "models/orders.csv", "csv"],
    ["tsv", "models/orders.csv", "tsv"],
    ["xml", "models/order.xml", "xml"],
    ["xsd", "models/order.xsd", "xsd"],
    ["json-schema", "models/orders.schema.json", "json-schema"],
    ["json-sample", "models/orders.sample.json", "json-sample"],
    ["dataset", "models/orders.dataset.json", "dataset"],
  ];
  for (const [name, relative, format] of seeds) {
    const seed = readSeed(relative);
    for (const [index, mutated] of mutations(seed, rng).entries()) {
      checkModel(`${name}/mutation-${index}`, format, mutated);
    }
    for (let index = 0; index < 8; index++) {
      const bytes = new Uint8Array(rng.below(256));
      for (let i = 0; i < bytes.length; i++) bytes[i] = rng.byte();
      checkModel(`${name}/noise-${index}`, format, bytes);
    }
  }
  // Huge shapes through the wasm boundary (bounded time/memory).
  const csvRows = ["id,name,qty"];
  for (let i = 0; i < 20_000; i++) csvRows.push(`${i},Widget ${i},${i % 97}`);
  const csv = new TextEncoder().encode(csvRows.join("\n"));
  const xmlItems = [];
  for (let i = 0; i < 10_000; i++) xmlItems.push(`<order id="${i}"><qty>${i % 97}</qty></order>`);
  const xml = new TextEncoder().encode(`<orders>${xmlItems.join("")}</orders>`);
  const jsonItems = [];
  for (let i = 0; i < 10_000; i++) jsonItems.push(`{"id":${i},"qty":${i % 97}}`);
  const json = new TextEncoder().encode(`[${jsonItems.join(",")}]`);
  for (const [format, bytes] of [
    ["csv", csv],
    ["xml", xml],
    ["json-sample", json],
  ]) {
    const started = Date.now();
    checkModel(`huge-${format}`, format, bytes);
    check(
      `huge-${format} stays bounded`,
      Date.now() - started < 30_000,
      `${bytes.length} bytes in ${Date.now() - started} ms`
    );
  }
  const deep = new TextEncoder().encode(`${"<n>".repeat(300)}x${"</n>".repeat(300)}`);
  let deepText = "";
  try {
    wasm.import_data_model("xml", deep);
  } catch (err) {
    deepText = thrownText(err);
  }
  check("deep model XML is typed (xml.depth)", deepText.startsWith("xml.depth at /"), deepText.slice(0, 100));
}

// ── the container decoder ────────────────────────────────────────────────────
function sha256(bytes) {
  return crypto.createHash("sha256").update(Buffer.from(bytes)).digest();
}

function rawContainer(declared, payload, name = "report.rpts", options = {}) {
  const nameBytes = Buffer.from(name, "utf8");
  const sha = options.sha ?? sha256(options.content ?? new Uint8Array(0));
  const out = Buffer.alloc(12 + 2 + nameBytes.length + 1 + 8 + 8 + 32 + payload.length);
  let pos = 0;
  out.write("RPTZ", 0, "ascii");
  pos = 4;
  out.writeUInt16LE(options.version ?? 1, pos);
  pos += 2;
  out.writeUInt8(options.flags ?? 0, pos);
  pos += 1;
  out.writeUInt8(options.reserved ?? 0, pos);
  pos += 1;
  out.writeUInt32LE(options.count ?? 1, pos);
  pos += 4;
  out.writeUInt16LE(nameBytes.length, pos);
  pos += 2;
  nameBytes.copy(out, pos);
  pos += nameBytes.length;
  out.writeUInt8(options.codec ?? 1, pos);
  pos += 1;
  out.writeBigUInt64LE(BigInt(declared), pos);
  pos += 8;
  out.writeBigUInt64LE(BigInt(options.stored ?? payload.length), pos);
  pos += 8;
  sha.copy(out, pos);
  pos += 32;
  Buffer.from(payload).copy(out, pos);
  return new Uint8Array(out);
}

/** Patches entry 0's uncompressedLen in a packed container (test-side). */
function patchDeclared(bytes, declared) {
  const copy = Uint8Array.from(bytes);
  // `Buffer.from(typedArray)` copies; a Buffer over the same memory writes in
  // place, which is what the patch needs.
  const view = Buffer.from(copy.buffer, copy.byteOffset, copy.byteLength);
  let pos = 12;
  const nameLen = view.readUInt16LE(pos);
  pos += 2 + nameLen + 1;
  view.writeBigUInt64LE(BigInt(declared), pos);
  return copy;
}

function expectContainerError(label, bytes, pattern) {
  for (const method of ["unpack_container", "load_bytes"]) {
    let text = "";
    try {
      runtime[method](bytes);
    } catch (err) {
      text = thrownText(err);
    }
    check(
      `${label}: ${method} is a typed rejection`,
      pattern.test(text),
      text.slice(0, 140)
    );
  }
  const probed = runtime.probe_container(bytes);
  check(`${label}: probe returns a boolean`, typeof probed === "boolean");
}

function fuzzContainer() {
  console.log("\ncontainer decoder:");
  const manifest = runtime.write_report(JSON.stringify(blankIr()));
  const packed = runtime.pack_reportset(
    manifest,
    JSON.stringify({ "assets/logo.png": PNG_BASE64 })
  );
  const original = Buffer.from(packed);

  // A valid round-trip is the seed.
  const entries = JSON.parse(runtime.unpack_container(packed));
  check("container: the seed round-trips", entries[0].name === "report.rpts");
  check("container: probe accepts the seed", runtime.probe_container(packed) === true);

  // Truncation: every 32nd length.
  for (let len = 0; len < original.length; len += 32) {
    expectContainerError(`truncate-${len}`, original.subarray(0, len), /./);
  }

  // Bit flips and overwrites on a fixed schedule.
  const rng = new Rng(0xdead_beef);
  for (let index = 0; index < 120; index++) {
    const copy = Uint8Array.from(original);
    for (let op = 0; op < 1 + rng.below(4); op++) {
      const offset = rng.below(copy.length);
      if (rng.below(2) === 0) copy[offset] ^= 1 << rng.below(8);
      else copy[offset] = rng.byte();
    }
    let ok = false;
    let text = "";
    try {
      runtime.unpack_container(copy);
      ok = true;
    } catch (err) {
      text = thrownText(err);
    }
    check(
      `mutation-${index}: rejection is a non-empty message`,
      ok || text.length > 0,
      text.slice(0, 100)
    );
  }

  // Crafted, documented shapes.
  expectContainerError(
    "bad magic",
    new Uint8Array([0x52, 0x50, 0x54]),
    /does not start with the RPTZ magic/
  );
  expectContainerError(
    "future version",
    Uint8Array.from([...original].map((b, i) => (i === 4 ? 2 : b))),
    /containerVersion 2/
  );
  {
    const reserved = Uint8Array.from(original);
    reserved[6] |= 0x80;
    expectContainerError("reserved flag bit", reserved, /reserved .* bits are set/);
  }
  expectContainerError(
    "entry count zero",
    rawContainer(1, new Uint8Array([3, 0]), "report.rpts", { count: 0 }),
    /entryCount 0 is outside 1..=4096/
  );
  expectContainerError(
    "entry count 4097",
    rawContainer(1, new Uint8Array([3, 0]), "report.rpts", { count: 4097 }),
    /entryCount 4097 is outside 1..=4096/
  );
  expectContainerError(
    "path traversal name",
    rawContainer(1, new Uint8Array([3, 0]), "../evil"),
    /invalid \.rptz entry name/
  );
  expectContainerError(
    "unknown entry",
    rawContainer(1, new Uint8Array([3, 0]), "other.txt"),
    /unknown \.rptz entry/
  );
  expectContainerError(
    "unknown codec",
    rawContainer(1, new Uint8Array([3, 0]), "report.rpts", { codec: 2 }),
    /unknown codec 2/
  );
  expectContainerError(
    "declared size above the 256 MiB cap",
    rawContainer(256 * 1024 * 1024 + 1, new Uint8Array([3, 0])),
    /expansion cap is 268435456/
  );
  expectContainerError(
    "declared 64 MiB above a tiny payload",
    patchDeclared(packed, 64 * 1024 * 1024),
    /declares 67108864 uncompressed bytes/
  );
  expectContainerError(
    "declared size below the real expansion",
    patchDeclared(packed, 10),
    /expands past its declared 10 uncompressed bytes/
  );
  {
    const hugeStored = rawContainer(1, new Uint8Array([3, 0]), "report.rpts", {
      stored: 1n << 40n,
    });
    let text = "";
    try {
      runtime.unpack_container(hugeStored);
    } catch (err) {
      text = thrownText(err);
    }
    check(
      "huge storedLen is a typed rejection",
      /truncated payload|does not fit this platform/.test(text),
      text.slice(0, 120)
    );
  }
  {
    const trailer = Uint8Array.from(original);
    trailer[trailer.length - 1] ^= 0xff;
    expectContainerError("trailer checksum", trailer, /sha256 mismatch/);
  }
  {
    const payload = Uint8Array.from(original);
    payload[payload.length - 40] ^= 0xff;
    let text = "";
    try {
      runtime.load_bytes(payload);
    } catch (err) {
      text = thrownText(err);
    }
    check("payload corruption is loud", text.length > 0, text.slice(0, 120));
  }

  // Zip-bomb memory: the declared-size case allocates the declared 64 MiB at
  // most, never the real expansion (the stream is the small seed).
  const before = process.memoryUsage().rss;
  for (let index = 0; index < 8; index++) {
    try {
      runtime.load_bytes(patchDeclared(packed, 64 * 1024 * 1024));
    } catch {
      // expected
    }
  }
  const after = process.memoryUsage().rss;
  check(
    "zip-bomb shapes stay inside the declared-size bound",
    after - before < 512 * 1024 * 1024,
    `${((after - before) / (1024 * 1024)).toFixed(1)} MiB`
  );
}

function blankIr() {
  const ir = irMod.blankIr();
  ir.meta.name = "Fuzz fixture";
  ir.document.children.push({
    id: "logo",
    kind: "image",
    image: { source: "assets/logo.png" },
    frame: { x: 0, y: 0, width: 40, height: 20 },
  });
  return ir;
}

const PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

// ── run ──────────────────────────────────────────────────────────────────────
const started = Date.now();
fuzzImporters();
fuzzModels();
fuzzContainer();
const elapsed = Date.now() - started;
check("the bounded run stays under 120 s", elapsed < 120_000, `${elapsed} ms`);

if (failures > 0) {
  console.error(`\n${failures} check(s) failed.`);
  process.exit(1);
}
console.log("\nAll importer/container fuzz checks passed.");
