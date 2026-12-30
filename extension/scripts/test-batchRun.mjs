// W3 batch run model gate: bundles the REAL vscode-free module
// (src/batchRun.ts) and exercises incremental JSONL persistence, partial-run
// tolerance, distinct-file summarization, loss catalog aggregation, failed
// entries, collision-safe output stems, legacy report projection and the
// explicit resume skip list.
import esbuild from "esbuild";
import fs from "node:fs";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import url from "node:url";

const here = path.dirname(url.fileURLToPath(import.meta.url));
const extRoot = path.resolve(here, "..");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-batch-run-"));
const bundle = path.join(tmp, "batchRun.mjs");

esbuild.buildSync({
  entryPoints: [path.join(extRoot, "src", "batchRun.ts")],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: bundle,
  logLevel: "silent",
});

let failed = 0;
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed += 1;
};
const eq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const mod = await import(url.pathToFileURL(bundle).href);
const source = fs.readFileSync(bundle, "utf8");
check("bundle loads in plain node without vscode", typeof mod.summarizeRun === "function");
check("bundle carries no vscode import", !/require\(["']vscode["']\)|from\s+["']vscode["']/.test(source));

try {
  // ── run id and loss breakdown ─────────────────────────────────────────────
  const runId = mod.makeRunId("convert", new Date("2026-12-23T10:11:12.345Z"), "abcd");
  check(
    "run id is timestamp-prefixed and filesystem-safe",
    runId === "2026-12-23T10-11-12-345Z-convert-abcd" && !/[\\/:*?"<>|]/.test(runId),
    runId
  );
  const breakdown = mod.lossBreakdown([
    { catalogId: "loss.expr", status: "open" },
    { catalogId: "loss.data.connections", status: "outOfScope" },
    { catalogId: "loss.expr", status: "open" },
  ]);
  check(
    "lossBreakdown aggregates and sorts by catalogId/status",
    eq(breakdown, [
      { catalogId: "loss.data.connections", status: "outOfScope", count: 1 },
      { catalogId: "loss.expr", status: "open", count: 2 },
    ]),
    JSON.stringify(breakdown)
  );

  // ── incremental JSONL survives a partial run (truncated last line) ───────
  const runDir = path.join(tmp, "runs", "2026-12-23T10-11-12-345Z-convert-abcd");
  const startedAt = "2026-12-23T10:11:12.345Z";
  const running = {
    schemaVersion: 1,
    id: "2026-12-23T10-11-12-345Z-convert-abcd",
    kind: "convert",
    status: "running",
    startedAt,
    planned: 3,
    counts: mod.emptyRunCounts(),
  };
  mod.writeRunJsonFile(runDir, running);
  const lossesA = [
    { catalogId: "loss.data.connections", status: "outOfScope", count: 2 },
    { catalogId: "loss.expr", status: "open", count: 1 },
  ];
  const entryA1 = {
    source: "orders.rdl",
    sourcePath: "legacy/a/orders.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "handlebars",
    ok: true,
    target: "imports/orders/export/handlebars/",
    lossCount: 3,
    losses: lossesA,
    elapsedMs: 12,
  };
  const entryA2 = {
    source: "orders.rdl",
    sourcePath: "legacy/a/orders.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "liquid",
    ok: true,
    target: "imports/orders/export/liquid/",
    lossCount: 3,
    losses: lossesA,
    elapsedMs: 8,
  };
  mod.appendEntryFile(runDir, entryA1);
  mod.appendEntryFile(runDir, entryA2);
  // Simulate a crash mid-append: a truncated trailing JSON line with no newline.
  fs.appendFileSync(
    path.join(runDir, "entries.jsonl"),
    '{"source":"customers.rdl","kind":"conv',
    "utf8"
  );
  const partial = mod.readRunDir(runDir);
  check("partial run.json is readable", partial.run?.status === "running" && partial.run?.id === running.id);
  check(
    "truncated last JSONL line is tolerated; complete entries remain",
    partial.entries.length === 2 && partial.entries[0].exporter === "handlebars" && partial.entries[1].exporter === "liquid",
    `${partial.entries.length}`
  );
  check(
    "partial summary counts distinct source file, not exporter rows",
    partial.summary.files === 1 &&
      partial.summary.succeeded === 1 &&
      partial.summary.skipped === 0 &&
      partial.summary.failed === 0 &&
      partial.summary.entries === 2 &&
      partial.summary.losses === 3,
    JSON.stringify(partial.summary)
  );
  check(
    "partial summary does not double-count repeated exporter loss breakdown",
    partial.summary.lossCatalog.length === 2 &&
      partial.summary.lossCatalog.find((l) => l.catalogId === "loss.data.connections")?.count === 2 &&
      partial.summary.lossCatalog.find((l) => l.catalogId === "loss.expr")?.count === 1,
    JSON.stringify(partial.summary.lossCatalog)
  );
  const completed = mod.withRunCounts(
    { ...partial.run, status: "completed", finishedAt: "2026-12-23T10:12:00.000Z" },
    partial.entries
  );
  mod.writeRunJsonFile(runDir, completed);
  const finished = mod.readRunDir(runDir);
  check(
    "run.json end state persists status/counts/finishedAt",
    finished.run?.status === "completed" &&
      finished.run?.finishedAt === "2026-12-23T10:12:00.000Z" &&
      finished.run?.counts.files === 1 &&
      finished.run?.counts.entries === 2 &&
      finished.run?.counts.losses === 3,
    JSON.stringify(finished.run)
  );

  // ── summarizer: distinct files, failures, losses, deterministic order ────
  const entries = [
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "handlebars",
      ok: true,
      target: "imports/a/export/handlebars/",
      lossCount: 3,
      losses: [
        { catalogId: "loss.data.connections", status: "outOfScope", count: 2 },
        { catalogId: "loss.expr", status: "open", count: 1 },
      ],
      elapsedMs: 10,
    },
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "liquid",
      ok: true,
      target: "imports/a/export/liquid/",
      lossCount: 3,
      losses: [
        { catalogId: "loss.data.connections", status: "outOfScope", count: 2 },
        { catalogId: "loss.expr", status: "open", count: 1 },
      ],
      elapsedMs: 7,
    },
    {
      source: "b.rpt",
      sourcePath: "legacy/sub/b.rpt",
      kind: "import",
      importer: "crystal",
      ok: true,
      target: "imports/b/b.rpts",
      lossCount: 1,
      losses: [{ catalogId: "loss.data.connections", status: "outOfScope", count: 1 }],
      elapsedMs: 20,
    },
    {
      source: "c.rdl",
      sourcePath: "legacy/c.rdl",
      kind: "convert",
      importer: "rdl",
      ok: false,
      target: "imports/c/c.rpts",
      error: "import boom",
      elapsedMs: 5,
    },
    {
      source: "d.rpt",
      sourcePath: "legacy/d.rpt",
      kind: "import",
      importer: "crystal",
      ok: true,
      skipped: true,
      target: "imports/d/d.rpts",
      elapsedMs: 1,
    },
    {
      source: "e.rdl",
      sourcePath: "legacy/e.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "handlebars",
      ok: true,
      target: "imports/e/export/handlebars/",
      elapsedMs: 6,
    },
    {
      source: "e.rdl",
      sourcePath: "legacy/e.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "liquid",
      ok: false,
      target: "imports/e/export/liquid/",
      error: "export failed",
      elapsedMs: 4,
    },
  ];
  const summary = mod.summarizeRun({ status: "completed", startedAt }, entries);
  check(
    "summarizer counts distinct files vs exporter entries",
    summary.files === 5 && summary.entries === 7 && summary.succeeded === 2 && summary.skipped === 1 && summary.failed === 2,
    JSON.stringify(summary)
  );
  check(
    "summarizer aggregates losses by catalogId across sources once per source",
    summary.losses === 4 &&
      summary.lossCatalog.find((l) => l.catalogId === "loss.data.connections" && l.status === "outOfScope")?.count === 3 &&
      summary.lossCatalog.find((l) => l.catalogId === "loss.expr" && l.status === "open")?.count === 1,
    JSON.stringify(summary.lossCatalog)
  );
  check(
    "summarizer lists failed entries with error in deterministic order",
    summary.errors.length === 2 &&
      summary.errors[0].source === "c.rdl" &&
      summary.errors[0].error === "import boom" &&
      summary.errors[1].source === "e.rdl" &&
      summary.errors[1].exporter === "liquid" &&
      summary.errors[1].error === "export failed" &&
      summary.failedEntries.length === 2,
    JSON.stringify(summary.errors)
  );
  const reversed = mod.summarizeRun({ status: "completed", startedAt }, [...entries].reverse());
  check(
    "summarizer output is order-independent (deterministic)",
    eq(
      {
        files: summary.files,
        succeeded: summary.succeeded,
        skipped: summary.skipped,
        failed: summary.failed,
        entries: summary.entries,
        losses: summary.losses,
        lossCatalog: summary.lossCatalog,
        errors: summary.errors,
        sourceKeys: summary.sourceKeys,
      },
      {
        files: reversed.files,
        succeeded: reversed.succeeded,
        skipped: reversed.skipped,
        failed: reversed.failed,
        entries: reversed.entries,
        losses: reversed.losses,
        lossCatalog: reversed.lossCatalog,
        errors: reversed.errors,
        sourceKeys: reversed.sourceKeys,
      }
    )
  );

  // ── collision-safe output stems for duplicate basenames ──────────────────
  const duplicateSources = [
    { key: "0", name: "orders.rdl", path: "C:/ws/legacy/a/orders.rdl" },
    { key: "1", name: "orders.rdl", path: "C:/ws/legacy/b/orders.rdl" },
    { key: "2", name: "order-summary.rdl", path: "C:/ws/legacy/order-summary.rdl" },
    { key: "3", name: "report.rpt", path: "C:/ws/legacy/1/report.rpt" },
  ];
  const stems = mod.assignOutputStems(duplicateSources);
  check(
    "unique stem preserves historical imports/<stem>/ layout",
    stems["2"] === "order-summary",
    stems["2"]
  );
  check(
    "reserved report stem still maps to report-import when unique",
    stems["3"] === "report-import",
    stems["3"]
  );
  const hashA = mod.disambiguatedStem("orders", duplicateSources[0].path);
  const hashB = mod.disambiguatedStem("orders", duplicateSources[1].path);
  check(
    "duplicate stems are disambiguated deterministically with -<hash8>",
    stems["0"] === hashA &&
      stems["1"] === hashB &&
      hashA !== hashB &&
      /^orders-[0-9a-f]{8}$/.test(hashA) &&
      /^orders-[0-9a-f]{8}$/.test(hashB),
    `${stems["0"]} | ${stems["1"]}`
  );
  const permuted = mod.assignOutputStems([...duplicateSources].reverse());
  check(
    "stem assignment is order-independent",
    permuted["0"] === stems["0"] && permuted["1"] === stems["1"] && permuted["2"] === stems["2"]
  );
  const reservedDuplicates = mod.assignOutputStems([
    { key: "a", name: "report.rpt", path: "C:/ws/a/report.rpt" },
    { key: "b", name: "report.rpt", path: "C:/ws/b/report.rpt" },
  ]);
  check(
    "duplicate reserved stems both get hashed suffixes",
    /^report-import-[0-9a-f]{8}$/.test(reservedDuplicates.a) &&
      /^report-import-[0-9a-f]{8}$/.test(reservedDuplicates.b) &&
      reservedDuplicates.a !== reservedDuplicates.b,
    JSON.stringify(reservedDuplicates)
  );
  const hashedName = `${hashA}.rdl`;
  const collisionGuard = mod.assignOutputStems([
    ...duplicateSources.slice(0, 2),
    { key: "u", name: hashedName, path: "C:/ws/legacy/unique.rdl" },
  ]);
  check(
    "assigned stems stay unique even when a unique file matches a hashed name",
    new Set(Object.values(collisionGuard).map((s) => s.toLowerCase())).size === 3 &&
      collisionGuard.u === mod.baseOutputStem(hashedName),
    JSON.stringify(collisionGuard)
  );

  // ── legacy batch-*-report.json compatibility ─────────────────────────────
  const legacy = mod.legacyBatchReport({ ...finished.run }, finished.entries);
  check(
    "legacy report keeps startedAt/finishedAt/entries envelope",
    legacy.startedAt === startedAt &&
      legacy.finishedAt === "2026-12-23T10:12:00.000Z" &&
      legacy.cancelled === undefined &&
      legacy.entries.length === 2
  );
  check(
    "legacy report entries carry all fields (including new loss breakdown/elapsed)",
    legacy.entries.every(
      (entry) =>
        typeof entry.source === "string" &&
        typeof entry.kind === "string" &&
        typeof entry.ok === "boolean" &&
        typeof entry.lossCount === "number" &&
        Array.isArray(entry.losses) &&
        typeof entry.elapsedMs === "number"
    )
  );
  const cancelledLegacy = mod.legacyBatchReport(
    { startedAt, finishedAt: "2026-12-23T10:12:00.000Z", status: "cancelled", cancelled: true },
    []
  );
  check(
    "legacy report keeps cancelled flag",
    cancelledLegacy.cancelled === true && cancelledLegacy.entries.length === 0
  );

  // ── resume skip list ─────────────────────────────────────────────────────
  const resumeEntries = [
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "handlebars",
      ok: true,
      target: "imports/a/export/handlebars/",
    },
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "liquid",
      ok: true,
      target: "imports/a/export/liquid/",
    },
    {
      source: "b.rdl",
      sourcePath: "legacy/b.rdl",
      kind: "convert",
      importer: "rdl",
      ok: false,
      error: "boom",
    },
    {
      source: "c.rdl",
      sourcePath: "legacy/c.rdl",
      kind: "convert",
      importer: "rdl",
      ok: true,
      skipped: true,
      target: "imports/c/c.rpts",
    },
    {
      source: "d.rdl",
      sourcePath: "legacy/d.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "handlebars",
      ok: true,
      target: "imports/d/export/handlebars/",
    },
    {
      source: "d.rdl",
      sourcePath: "legacy/d.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "liquid",
      ok: false,
      error: "export boom",
    },
  ];
  const skip = mod.resumeSkipList(resumeEntries);
  check(
    "resume skip list includes only completed sources",
    eq(skip.sources, ["legacy/a.rdl"]),
    JSON.stringify(skip.sources)
  );
  check(
    "resume skip list exposes completed target and entry keys (partial resume)",
    skip.targets.includes("imports/a/export/handlebars/") &&
      skip.targets.includes("imports/a/export/liquid/") &&
      skip.targets.includes("imports/d/export/handlebars/") &&
      !skip.targets.includes("imports/c/c.rpts") &&
      skip.entries.includes(mod.resumeEntryKey("convert", "legacy/a.rdl", "handlebars")) &&
      skip.entries.includes(mod.resumeEntryKey("convert", "legacy/d.rdl", "handlebars")) &&
      !skip.entries.includes(mod.resumeEntryKey("convert", "legacy/d.rdl", "liquid")),
    JSON.stringify(skip)
  );
  const resumeDir = path.join(tmp, "resume-run");
  mod.writeRunJsonFile(resumeDir, {
    schemaVersion: 1,
    id: "resume-run",
    kind: "convert",
    status: "cancelled",
    startedAt,
    cancelled: true,
    counts: mod.emptyRunCounts(),
  });
  for (const entry of resumeEntries) {
    mod.appendEntryFile(resumeDir, entry);
  }
  const fromDir = mod.resumeFromDir(resumeDir);
  check("resumeFromDir reads completed source/target keys from the run dir", eq(fromDir, skip));

  // ── listRuns ordering ────────────────────────────────────────────────────
  const runsRoot = path.join(tmp, "list-runs");
  const older = path.join(runsRoot, "2026-12-22T09-00-00-000Z-import-aaaa");
  const newer = path.join(runsRoot, "2026-12-23T09-00-00-000Z-import-bbbb");
  mod.writeRunJsonFile(older, {
    schemaVersion: 1,
    id: "2026-12-22T09-00-00-000Z-import-aaaa",
    kind: "import",
    status: "completed",
    startedAt: "2026-12-22T09:00:00.000Z",
    finishedAt: "2026-12-22T09:01:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  mod.writeRunJsonFile(newer, {
    schemaVersion: 1,
    id: "2026-12-23T09-00-00-000Z-import-bbbb",
    kind: "import",
    status: "running",
    startedAt: "2026-12-23T09:00:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  const listed = mod.listRuns(runsRoot);
  check(
    "listRuns returns readable runs newest first",
    listed.length >= 2 &&
      listed[0].id === "2026-12-23T09-00-00-000Z-import-bbbb" &&
      listed[1].id === "2026-12-22T09-00-00-000Z-import-aaaa",
    listed.map((run) => run.id).join(", ")
  );

  // ── truncated tail WITHOUT newline: next append must not merge lines ─────
  const tailDir = path.join(tmp, "tail-run");
  mod.writeRunJsonFile(tailDir, {
    schemaVersion: 1,
    id: "tail-run",
    kind: "convert",
    status: "running",
    startedAt,
    counts: mod.emptyRunCounts(),
  });
  mod.appendEntryFile(tailDir, {
    source: "first.rdl",
    sourcePath: "legacy/first.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "handlebars",
    ok: true,
    target: "imports/first/export/handlebars/",
  });
  fs.appendFileSync(
    path.join(tailDir, "entries.jsonl"),
    '{"source":"cut-without-newline","kind":"convert"',
    "utf8"
  );
  mod.appendEntryFile(tailDir, {
    source: "second.rdl",
    sourcePath: "legacy/second.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "handlebars",
    ok: true,
    target: "imports/second/export/handlebars/",
  });
  const tailText = fs.readFileSync(path.join(tailDir, "entries.jsonl"), "utf8");
  check(
    "appendEntryFile separates a truncated tail lacking a trailing newline",
    tailText.includes('cut-without-newline","kind":"convert"\n{"source":"second.rdl"'),
    tailText.slice(-160)
  );
  const tailLoaded = mod.readRunDir(tailDir);
  check(
    "entry appended after a truncated tail stays parseable",
    tailLoaded.entries.length === 2 &&
      tailLoaded.entries[0].source === "first.rdl" &&
      tailLoaded.entries[1].source === "second.rdl" &&
      tailLoaded.summary.files === 2 &&
      tailLoaded.summary.succeeded === 2,
    JSON.stringify(tailLoaded.entries.map((entry) => entry.source))
  );
  const tailAsyncDir = path.join(tmp, "tail-run-async");
  mod.writeRunJsonFile(tailAsyncDir, {
    schemaVersion: 1,
    id: "tail-run-async",
    kind: "import",
    status: "running",
    startedAt,
    counts: mod.emptyRunCounts(),
  });
  await mod.appendEntryFileAsync(tailAsyncDir, {
    source: "a.rpt",
    sourcePath: "legacy/a.rpt",
    kind: "import",
    importer: "crystal",
    ok: true,
  });
  fs.appendFileSync(
    path.join(tailAsyncDir, "entries.jsonl"),
    '{"source":"partial',
    "utf8"
  );
  await mod.appendEntryFileAsync(tailAsyncDir, {
    source: "b.rpt",
    sourcePath: "legacy/b.rpt",
    kind: "import",
    importer: "crystal",
    ok: true,
  });
  check(
    "appendEntryFileAsync also repairs a truncated tail without newline",
    mod.readRunDir(tailAsyncDir).entries.length === 2,
    JSON.stringify(mod.readRunDir(tailAsyncDir).entries.map((entry) => entry.source))
  );

  // ── corrupt run.json: synthesize from entries, warning, resume works ─────
  const corruptDir = path.join(tmp, "corrupt-run");
  fs.mkdirSync(corruptDir, { recursive: true });
  fs.writeFileSync(path.join(corruptDir, "run.json"), '{"id":"corrupt",', "utf8");
  mod.appendEntryFile(corruptDir, {
    source: "ok.rdl",
    sourcePath: "legacy/ok.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "handlebars",
    ok: true,
    target: "imports/ok/export/handlebars/",
  });
  mod.appendEntryFile(corruptDir, {
    source: "bad.rdl",
    sourcePath: "legacy/bad.rdl",
    kind: "convert",
    importer: "rdl",
    ok: false,
    error: "import failed",
  });
  const corrupt = mod.readRunDir(corruptDir);
  check(
    "corrupt run.json synthesizes kind/status from entries with warning",
    corrupt.warning === "run-json-unreadable" &&
      corrupt.run?.kind === "convert" &&
      corrupt.run?.status === "failed" &&
      corrupt.entries.length === 2 &&
      corrupt.summary.files === 2 &&
      corrupt.summary.succeeded === 1 &&
      corrupt.summary.failed === 1,
    JSON.stringify({ warning: corrupt.warning, run: corrupt.run, summary: corrupt.summary })
  );
  const corruptResume = mod.resumeFromDir(corruptDir);
  check(
    "corrupt run.json still allows resume from entries.jsonl",
    eq(corruptResume.sources, ["legacy/ok.rdl"]) &&
      corruptResume.entries.includes(mod.resumeEntryKey("convert", "legacy/ok.rdl", "handlebars")),
    JSON.stringify(corruptResume)
  );
  const missingRunDir = path.join(tmp, "missing-run-json");
  mod.appendEntryFile(missingRunDir, {
    source: "only.rpt",
    sourcePath: "legacy/only.rpt",
    kind: "import",
    importer: "crystal",
    ok: true,
  });
  const missingRun = mod.readRunDir(missingRunDir);
  check(
    "missing run.json with entries.jsonl is synthesized with warning",
    missingRun.warning === "run-json-unreadable" &&
      missingRun.run?.kind === "import" &&
      missingRun.summary.files === 1
  );

  // ── atomic run.json writes leave no temp files ───────────────────────────
  mod.writeRunJsonFile(resumeDir, {
    ...mod.readRunDir(resumeDir).run,
    status: "failed",
    finishedAt: "2026-12-23T10:30:00.000Z",
  });
  const resumeDirFiles = fs.readdirSync(resumeDir);
  check(
    "atomic run.json write leaves no temporary files",
    resumeDirFiles.includes("run.json") &&
      !resumeDirFiles.some((name) => name.endsWith(".tmp")) &&
      mod.parseRunJson(fs.readFileSync(path.join(resumeDir, "run.json"), "utf8"))?.status === "failed",
    resumeDirFiles.join(", ")
  );

  // ── unique run dir creation retries on collision ─────────────────────────
  const uniqueRoot = path.join(tmp, "unique-runs");
  const fixedNow = new Date("2026-12-23T11:00:00.000Z");
  fs.mkdirSync(path.join(uniqueRoot, mod.makeRunId("import", fixedNow, "same")), { recursive: true });
  const picks = ["same", "next"];
  const created = mod.createRunDirSync(uniqueRoot, "import", fixedNow, () => picks.shift() ?? "more");
  check(
    "createRunDirSync retries on an existing run id",
    created.id === mod.makeRunId("import", fixedNow, "next") &&
      fs.existsSync(path.join(uniqueRoot, created.id)) &&
      picks.length === 0,
    created.id
  );

  // ── incremental accumulator matches summarizeRun ─────────────────────────
  const accEntries = [
    ...entries,
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "razor",
      ok: true,
      target: "imports/a/export/razor/",
      lossCount: 3,
      losses: [
        { catalogId: "loss.data.connections", status: "outOfScope", count: 2 },
        { catalogId: "loss.expr", status: "open", count: 1 },
      ],
    },
  ];
  const accumulator = new mod.BatchRunAccumulator();
  let accumulatorMatches = true;
  for (let i = 0; i < accEntries.length; i += 1) {
    accumulator.add(accEntries[i]);
    const expected = mod.summarizeRun(undefined, accEntries.slice(0, i + 1));
    const actual = accumulator.counts();
    if (
      actual.files !== expected.files ||
      actual.succeeded !== expected.succeeded ||
      actual.skipped !== expected.skipped ||
      actual.failed !== expected.failed ||
      actual.entries !== expected.entries ||
      actual.losses !== expected.losses
    ) {
      accumulatorMatches = false;
      break;
    }
  }
  check(
    "incremental BatchRunAccumulator matches summarizeRun after every entry",
    accumulatorMatches,
    JSON.stringify(accumulator.counts())
  );
  const summaryCounts = mod.summarizeRun(undefined, accEntries);
  check(
    "incremental accumulator final counts equal summarizeRun counts",
    accumulator.counts().files === summaryCounts.files &&
      accumulator.counts().succeeded === summaryCounts.succeeded &&
      accumulator.counts().skipped === summaryCounts.skipped &&
      accumulator.counts().failed === summaryCounts.failed &&
      accumulator.counts().entries === summaryCounts.entries &&
      accumulator.counts().losses === summaryCounts.losses
  );

  // ── code-point deterministic ordering ────────────────────────────────────
  const cpSummary = mod.summarizeRun(undefined, [
    { source: "a.rdl", kind: "import", ok: true },
    { source: "B.rdl", kind: "import", ok: true },
    { source: "A.rdl", kind: "import", ok: true },
  ]);
  check(
    "summarizer orders source keys by code point (not locale)",
    eq(cpSummary.sourceKeys, ["A.rdl", "B.rdl", "a.rdl"]),
    JSON.stringify(cpSummary.sourceKeys)
  );

  // ── final status: mixed success/failure is failed so retry is offered ────
  check(
    "finalRunStatus: cancelled wins, any failure marks failed, clean is completed",
    mod.finalRunStatus(true, { files: 1, succeeded: 1, skipped: 0, failed: 0, entries: 1, losses: 0 }) === "cancelled" &&
      mod.finalRunStatus(false, { files: 2, succeeded: 1, skipped: 0, failed: 1, entries: 2, losses: 0 }) === "failed" &&
      mod.finalRunStatus(false, { files: 2, succeeded: 1, skipped: 1, failed: 0, entries: 2, losses: 0 }) === "completed"
  );

  // ── chained resume + convert partial resume planning ─────────────────────
  const chainedEntries = [
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      exporter: "handlebars",
      ok: true,
      skipped: true,
      resumed: true,
      target: "imports/a/export/handlebars/",
    },
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      exporter: "liquid",
      ok: true,
      target: "imports/a/export/liquid/",
    },
    {
      source: "b.rpt",
      sourcePath: "legacy/b.rpt",
      kind: "import",
      ok: true,
      skipped: true,
      resumed: true,
      target: "imports/b/b.rpts",
    },
  ];
  const chained = mod.resumeSkipList(chainedEntries);
  check(
    "resumeSkipList treats resumed rows as completed (chained resume)",
    eq(chained.sources, ["legacy/a.rdl", "legacy/b.rpt"]) &&
      chained.entries.includes(mod.resumeEntryKey("convert", "legacy/a.rdl", "handlebars")) &&
      chained.entries.includes(mod.resumeEntryKey("convert", "legacy/a.rdl", "liquid")) &&
      chained.targets.includes("imports/a/export/handlebars/"),
    JSON.stringify(chained)
  );
  const partialResume = {
    sources: [],
    targets: ["imports/a/export/handlebars/"],
    entries: [mod.resumeEntryKey("convert", "legacy/a.rdl", "handlebars")],
    legacySources: [],
  };
  const partialPlan = mod.planSourceResume(
    partialResume,
    "convert",
    "legacy/a.rdl",
    "a.rdl",
    ["handlebars", "liquid"],
    true
  );
  check(
    "convert partial resume reuses existing IR and runs only missing exporters",
    eq(partialPlan.completedExporters, ["handlebars"]) &&
      eq(partialPlan.missingExporters, ["liquid"]) &&
      partialPlan.reuseExistingIr === true &&
      partialPlan.allExportersCompleted === false,
    JSON.stringify(partialPlan)
  );
  const allPlan = mod.planSourceResume(
    partialResume,
    "convert",
    "legacy/a.rdl",
    "a.rdl",
    ["handlebars"],
    true
  );
  check(
    "convert skips a source only when every selected exporter is completed",
    allPlan.allExportersCompleted === true &&
      allPlan.missingExporters.length === 0,
    JSON.stringify(allPlan)
  );
  const addedExporterPlan = mod.planSourceResume(
    chained,
    "convert",
    "legacy/a.rdl",
    "a.rdl",
    ["handlebars", "liquid", "razor"],
    true
  );
  check(
    "newly selected exporter is not skipped for a previously completed source",
    eq(addedExporterPlan.completedExporters, ["handlebars", "liquid"]) &&
      eq(addedExporterPlan.missingExporters, ["razor"]) &&
      addedExporterPlan.allExportersCompleted === false &&
      addedExporterPlan.reuseExistingIr === true,
    JSON.stringify(addedExporterPlan)
  );
  const legacyResume = {
    sources: ["orders.rdl"],
    targets: [],
    entries: [mod.resumeEntryKey("import", "orders.rdl", undefined)],
    legacySources: ["orders.rdl"],
  };
  check(
    "legacy basename-only resume matches only when the selected basename is unique",
    mod.planSourceResume(legacyResume, "import", "dir1/orders.rdl", "orders.rdl", [], true).matchedSource === true &&
      mod.planSourceResume(legacyResume, "import", "dir2/orders.rdl", "orders.rdl", [], false).matchedSource === false,
    "basename fallback must not skip duplicate-basename files"
  );
  const attemptedResume = {
    sources: [],
    targets: [],
    entries: [],
    legacySources: [],
    attemptedSources: ["legacy/b.rdl"],
  };
  const attemptedPlan = mod.planSourceResume(
    attemptedResume,
    "convert",
    "legacy/b.rdl",
    "b.rdl",
    ["handlebars", "liquid"],
    true
  );
  check(
    "attempted source (import ok, exporters failed) is flagged for existing-IR reuse",
    attemptedPlan.attemptedSource === true &&
      attemptedPlan.matchedSource === false &&
      attemptedPlan.reuseExistingIr === false &&
      attemptedPlan.missingExporters.length === 2,
    JSON.stringify(attemptedPlan)
  );
  const pathResume = {
    sources: ["dir1/orders.rdl"],
    targets: [],
    entries: [],
    legacySources: [],
  };
  check(
    "sourcePath resume never falls back to a different same-basename file",
    mod.planSourceResume(pathResume, "import", "dir1/orders.rdl", "orders.rdl", [], true).matchedSource === true &&
      mod.planSourceResume(pathResume, "import", "dir2/orders.rdl", "orders.rdl", [], true).matchedSource === false
  );

  // ── collectImportFilesTree: symlinks skipped, filters, code-point order ──
  const tree = {
    "": [
      { name: "z.rdl", type: mod.FILE_TYPE_FILE, path: "z.rdl" },
      { name: "B.rpt", type: mod.FILE_TYPE_FILE, path: "B.rpt" },
      { name: "a.rdl", type: mod.FILE_TYPE_FILE, path: "a.rdl" },
      { name: "skip.txt", type: mod.FILE_TYPE_FILE, path: "skip.txt" },
      { name: "link.rdl", type: mod.FILE_TYPE_FILE | mod.FILE_TYPE_SYMBOLIC_LINK, path: "link.rdl" },
      { name: "loop", type: mod.FILE_TYPE_DIRECTORY | mod.FILE_TYPE_SYMBOLIC_LINK, path: "loop" },
      { name: ".hidden", type: mod.FILE_TYPE_DIRECTORY, path: ".hidden" },
      { name: "node_modules", type: mod.FILE_TYPE_DIRECTORY, path: "node_modules" },
      { name: "sub", type: mod.FILE_TYPE_DIRECTORY, path: "sub" },
    ],
    sub: [
      { name: "inner.rptdesign", type: mod.FILE_TYPE_FILE, path: "sub/inner.rptdesign" },
      { name: "Orders.RDL", type: mod.FILE_TYPE_FILE, path: "sub/Orders.RDL" },
    ],
  };
  const readDirs = [];
  const collected = await mod.collectImportFilesTree(
    "",
    async (dir) => {
      readDirs.push(dir);
      return tree[dir] ?? [];
    },
    new Set(["rdl", "rpt", "rptdesign"])
  );
  check(
    "collectImportFilesTree skips symlinks/hidden/node_modules and sorts by code point",
    eq(collected, ["B.rpt", "a.rdl", "sub/Orders.RDL", "sub/inner.rptdesign", "z.rdl"]) &&
      eq(readDirs, ["", "sub"]),
    JSON.stringify({ collected, readDirs })
  );

  // ── batchTree provider + commands (bundled with a vscode stub) ───────────
  const stubDir = path.join(tmp, "tree-stubs");
  fs.mkdirSync(stubDir, { recursive: true });
  const vscodeStub = `
const path = require("node:path");
const fs = require("node:fs");
class EventEmitter {
  constructor() { this.listeners = new Set(); this.event = (listener) => { this.listeners.add(listener); return { dispose: () => this.listeners.delete(listener) }; }; }
  fire(value) { for (const listener of [...this.listeners]) listener(value); }
  dispose() { this.listeners.clear(); }
}
class TreeItem { constructor(label, collapsibleState) { this.label = label; this.collapsibleState = collapsibleState; } }
class ThemeIcon { constructor(id, color) { this.id = id; this.color = color; } }
class ThemeColor { constructor(id) { this.id = id; } }
const FileType = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
function makeUri(fsPath) { return { fsPath, path: String(fsPath).replace(/\\\\/g, "/"), toString() { return "file:///" + String(fsPath).replace(/\\\\/g, "/").replace(/^\\/+/, ""); } }; }
const Uri = { file: makeUri, joinPath(uri, ...parts) { return makeUri(path.join(uri.fsPath, ...parts)); } };
const calls = [];
globalThis.__batchTestCommands = calls;
const workspace = {
  getConfiguration() { return { get(key, fallback) { if (key === "batchDir") return globalThis.__batchTestBatchDir ?? "imports"; return fallback; } }; },
  fs: { async stat(uri) { const st = fs.statSync(uri.fsPath); return { type: st.isDirectory() ? FileType.Directory : FileType.File }; } },
};
const commands = { async executeCommand(cmd, ...args) { calls.push({ cmd, args }); } };
module.exports = { EventEmitter, TreeItem, ThemeIcon, ThemeColor, FileType, Uri, workspace, commands, TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 } };
`;
  const irStoreStub = `module.exports = { workspaceRoot: () => globalThis.__batchTestRoot ?? undefined };`;
  const treeEntry = path.join(stubDir, "tree-entry.ts");
  fs.writeFileSync(
    treeEntry,
    `export { BatchRunsTreeProvider, openBatchRunCommand, openBatchEntryCommand } from ${JSON.stringify(path.join(extRoot, "src", "sidebar", "batchTree.ts"))};\nexport { setSidebarCopyLocale } from ${JSON.stringify(path.join(extRoot, "src", "sidebar", "sidebarCopy.ts"))};\n`,
    "utf8"
  );
  const treeBundle = path.join(tmp, "batchTree.cjs");
  await esbuild.build({
    entryPoints: [treeEntry],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: treeBundle,
    logLevel: "silent",
    plugins: [
      {
        name: "stub-vscode",
        setup(build) {
          build.onResolve({ filter: /^vscode$/ }, () => ({ path: "vscode", namespace: "stub" }));
          build.onResolve({ filter: /^\.\.\/irStore$/ }, (args) =>
            args.importer.endsWith("batchTree.ts")
              ? { path: "irStore", namespace: "stub" }
              : undefined
          );
          build.onLoad({ filter: /.*/, namespace: "stub" }, (args) => ({
            contents: args.path === "vscode" ? vscodeStub : irStoreStub,
            loader: "js",
          }));
        },
      },
    ],
  });
  const requireCjs = createRequire(import.meta.url);
  const treeMod = requireCjs(treeBundle);
  const treeWs = path.join(tmp, "tree-workspace");
  const treeRuns = path.join(treeWs, "imports", "runs");
  fs.mkdirSync(treeRuns, { recursive: true });
  globalThis.__batchTestRoot = treeModRoot(treeWs);
  globalThis.__batchTestBatchDir = "imports";
  function treeModRoot(fsPath) {
    return { fsPath, path: fsPath.replace(/\\/g, "/"), toString: () => `file:///${fsPath.replace(/\\/g, "/")}` };
  }
  const view = { message: undefined, badge: undefined };
  const provider = new treeMod.BatchRunsTreeProvider();
  provider.attach(view);
  globalThis.__batchTestRoot = undefined;
  provider.refresh();
  check(
    "batchTree shows an empty-workspace message without a folder",
    view.message === "Open a folder to see batch runs.",
    view.message
  );
  globalThis.__batchTestRoot = treeModRoot(treeWs);
  provider.refresh();
  check(
    "batchTree shows an empty-runs message in a workspace without runs",
    view.message === "No batch runs yet.",
    view.message
  );

  // Older failed run with 5 failures + latest run with 1 failure and losses.
  const oldRunDir = path.join(treeRuns, "2026-12-22T09-00-00-000Z-convert-old");
  mod.writeRunJsonFile(oldRunDir, {
    schemaVersion: 1,
    id: "2026-12-22T09-00-00-000Z-convert-old",
    kind: "convert",
    status: "failed",
    startedAt: "2026-12-22T09:00:00.000Z",
    finishedAt: "2026-12-22T09:01:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  for (let i = 0; i < 5; i += 1) {
    mod.appendEntryFile(oldRunDir, {
      source: `old${i}.rdl`,
      sourcePath: `legacy/old${i}.rdl`,
      kind: "convert",
      ok: false,
      error: `old failure ${i}`,
    });
  }
  const latestRunDir = path.join(treeRuns, "2026-12-23T10-00-00-000Z-convert-tree");
  const latestEntries = [
    {
      source: "a.rdl",
      sourcePath: "legacy/a.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "handlebars",
      ok: true,
      target: "imports/a/export/handlebars/index.html",
      lossCount: 2,
      losses: [{ catalogId: "loss.data.connections", status: "outOfScope", count: 2 }],
      elapsedMs: 12,
    },
    {
      source: "b.rdl",
      sourcePath: "legacy/b.rdl",
      kind: "convert",
      importer: "rdl",
      exporter: "liquid",
      ok: false,
      target: "imports/b/export/liquid/index.html",
      error: "**boom** [link](https://example.invalid)",
      elapsedMs: 4,
    },
  ];
  mod.writeRunJsonFile(latestRunDir, {
    schemaVersion: 1,
    id: "2026-12-23T10-00-00-000Z-convert-tree",
    kind: "convert",
    status: "failed",
    startedAt: "2026-12-23T10:00:00.000Z",
    finishedAt: "2026-12-23T10:01:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  for (const entry of latestEntries) {
    mod.appendEntryFile(latestRunDir, entry);
  }
  const targetFile = path.join(treeWs, "imports", "a", "export", "handlebars", "index.html");
  fs.mkdirSync(path.dirname(targetFile), { recursive: true });
  fs.writeFileSync(targetFile, "<html/>", "utf8");

  provider.refresh();
  const runNodes = provider.getChildren();
  check(
    "batchTree lists runs most recent first",
    runNodes.length === 2 &&
      runNodes[0].loaded.id === "2026-12-23T10-00-00-000Z-convert-tree" &&
      runNodes[1].loaded.id === "2026-12-22T09-00-00-000Z-convert-old",
    runNodes.map((node) => node.loaded.id).join(", ")
  );
  const latestRunItem = provider.getTreeItem(runNodes[0]);
  check(
    "batchTree badge reflects the latest run failures, not all history",
    view.badge?.value === 1 && typeof latestRunItem.tooltip === "string",
    JSON.stringify(view.badge)
  );
  const runChildren = provider.getChildren(runNodes[0]);
  const lossGroup = runChildren.find((node) => node.kind === "group" && node.group === "losses");
  const failedGroup = runChildren.find((node) => node.kind === "group" && node.group === "failed");
  check(
    "batchTree run expands to summary, loss breakdown, failed entries and entries",
    runChildren.some((node) => node.kind === "summary") &&
      !!lossGroup &&
      !!failedGroup &&
      runChildren.some((node) => node.kind === "group" && node.group === "entries")
  );
  const lossNodes = provider.getChildren(lossGroup);
  const lossItem = provider.getTreeItem(lossNodes[0]);
  check(
    "batchTree loss row uses human loss title/status and localized loss count (EN)",
    lossItem.label === "Database connection" &&
      String(lossItem.description).includes("Not portable") &&
      String(lossItem.description).includes("2 loss(es)") &&
      typeof lossItem.tooltip === "string" &&
      String(lossItem.tooltip).includes("loss.data.connections"),
    `${lossItem.label} | ${lossItem.description}`
  );
  treeMod.setSidebarCopyLocale("it");
  const lossItemIt = provider.getTreeItem(lossNodes[0]);
  check(
    "batchTree loss row is localized in Italian",
    lossItemIt.label === "Connessione al database" &&
      String(lossItemIt.description).includes("Non trasferibile") &&
      String(lossItemIt.description).includes("2 perdita/e"),
    `${lossItemIt.label} | ${lossItemIt.description}`
  );
  treeMod.setSidebarCopyLocale("en");
  const failedNodes = provider.getChildren(failedGroup);
  const failedItem = provider.getTreeItem(failedNodes[0]);
  check(
    "batchTree failed row uses plain-string tooltip (no Markdown injection)",
    typeof failedItem.tooltip === "string" &&
      failedItem.tooltip.includes("**boom**") &&
      String(failedItem.description).includes("**boom**"),
    String(failedItem.tooltip)
  );
  const entryGroup = runChildren.find((node) => node.kind === "group" && node.group === "entries");
  const entryNodes = provider.getChildren(entryGroup);
  const okEntryNode = entryNodes.find((node) => node.kind === "entry" && node.entry.ok);
  const badEntryNode = entryNodes.find((node) => node.kind === "entry" && !node.entry.ok);
  const calls = globalThis.__batchTestCommands;
  calls.length = 0;
  await treeMod.openBatchRunCommand(runNodes[0]);
  check(
    "openBatchRunCommand opens run.json",
    calls.length === 1 &&
      calls[0].cmd === "vscode.open" &&
      String(calls[0].args[0].fsPath).endsWith(path.join("runs", "2026-12-23T10-00-00-000Z-convert-tree", "run.json")),
    JSON.stringify(calls.map((call) => call.cmd))
  );
  calls.length = 0;
  await treeMod.openBatchEntryCommand(okEntryNode);
  check(
    "openBatchEntryCommand opens an existing target file",
    calls.length === 1 &&
      calls[0].cmd === "vscode.open" &&
      calls[0].args[0].fsPath === targetFile,
    JSON.stringify(calls.map((call) => call.args?.[0]?.fsPath))
  );
  calls.length = 0;
  await treeMod.openBatchEntryCommand(badEntryNode);
  check(
    "openBatchEntryCommand falls back to run.json when the target is missing",
    calls.length === 1 &&
      calls[0].cmd === "vscode.open" &&
      String(calls[0].args[0].fsPath).endsWith("run.json"),
    JSON.stringify(calls.map((call) => call.args?.[0]?.fsPath))
  );

  // Badge clears when the latest run is clean, even if an older run failed.
  const cleanRunDir = path.join(treeRuns, "2026-12-24T08-00-00-000Z-import-clean");
  mod.writeRunJsonFile(cleanRunDir, {
    schemaVersion: 1,
    id: "2026-12-24T08-00-00-000Z-import-clean",
    kind: "import",
    status: "completed",
    startedAt: "2026-12-24T08:00:00.000Z",
    finishedAt: "2026-12-24T08:01:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  mod.appendEntryFile(cleanRunDir, {
    source: "clean.rpt",
    sourcePath: "legacy/clean.rpt",
    kind: "import",
    importer: "crystal",
    ok: true,
  });
  provider.refresh();
  check(
    "batchTree badge clears when the latest run has no failures",
    view.badge === undefined,
    JSON.stringify(view.badge)
  );

  // Corrupt run.json run shows warning tooltip and synthesized kind/status.
  const corruptTreeDir = path.join(treeRuns, "2026-12-25T08-00-00-000Z-convert-corrupt");
  fs.mkdirSync(corruptTreeDir, { recursive: true });
  fs.writeFileSync(path.join(corruptTreeDir, "run.json"), "{not json", "utf8");
  mod.appendEntryFile(corruptTreeDir, {
    source: "x.rdl",
    sourcePath: "legacy/x.rdl",
    kind: "convert",
    importer: "rdl",
    ok: false,
    error: "corrupt run test",
  });
  provider.refresh();
  const corruptNode = provider.getChildren().find((node) => node.loaded.id === "2026-12-25T08-00-00-000Z-convert-corrupt");
  const corruptItem = provider.getTreeItem(corruptNode);
  check(
    "batchTree surfaces corrupt run.json warning in the tooltip",
    corruptNode.loaded.warning === "run-json-unreadable" &&
      corruptNode.loaded.run.kind === "convert" &&
      typeof corruptItem.tooltip === "string" &&
      corruptItem.tooltip.includes("run.json is unreadable"),
    String(corruptItem.tooltip)
  );
  provider.dispose();
  delete globalThis.__batchTestRoot;
  delete globalThis.__batchTestBatchDir;
  delete globalThis.__batchTestCommands;

  // ── batchConvert partial/chained resume flow (bundled with module stubs) ──
  const flowStubDir = path.join(tmp, "flow-stubs");
  fs.mkdirSync(flowStubDir, { recursive: true });
  const flowVscodeStub = `
const path = require("node:path");
const fsp = require("node:fs/promises");
const FileType = { Unknown: 0, File: 1, Directory: 2, SymbolicLink: 64 };
function makeUri(fsPath) { return { fsPath, path: String(fsPath).replace(/\\\\/g, "/"), toString() { return "file:///" + String(fsPath).replace(/\\\\/g, "/"); } }; }
const Uri = { file: makeUri, joinPath(uri, ...parts) { return makeUri(path.join(uri.fsPath, ...parts)); } };
const workspace = {
  getConfiguration() { return { get(key, fallback) { if (key === "batchDir") return globalThis.__flowBatchDir ?? "imports"; if (key === "razorModelNamespace") return "Test"; return fallback; } }; },
  asRelativePath(uri) { const root = globalThis.__flowRoot?.fsPath ?? ""; return path.relative(root, uri.fsPath).replace(/\\\\/g, "/"); },
  fs: {
    async createDirectory(uri) { await fsp.mkdir(uri.fsPath, { recursive: true }); },
    async readFile(uri) { return new Uint8Array(await fsp.readFile(uri.fsPath)); },
    async writeFile(uri, bytes) { await fsp.mkdir(path.dirname(uri.fsPath), { recursive: true }); await fsp.writeFile(uri.fsPath, Buffer.from(bytes)); },
    async stat(uri) { const st = await fsp.stat(uri.fsPath); return { type: st.isDirectory() ? FileType.Directory : FileType.File }; },
  },
};
const window = {
  async withProgress(options, task) {
    const listeners = [];
    const token = {
      isCancellationRequested: false,
      onCancellationRequested(listener) {
        listeners.push(listener);
        return { dispose() { const index = listeners.indexOf(listener); if (index >= 0) listeners.splice(index, 1); } };
      },
    };
    globalThis.__flowTokenCancel = () => {
      token.isCancellationRequested = true;
      for (const listener of [...listeners]) listener();
    };
    return task({ report() { if (globalThis.__flowThrowOnProgress) throw new Error("progress exploded"); } }, token);
  },
  async showQuickPick(items) {
    const list = await Promise.resolve(items);
    const first = list && list[0];
    if (first && "mode" in first) return globalThis.__flowQuickPick?.("source", list);
    if (first && "exporter" in first) return globalThis.__flowQuickPick?.("exporters", list);
    if (first && "resume" in first) return globalThis.__flowQuickPick?.("resume", list);
    if (first && "project" in first) return globalThis.__flowQuickPick?.("projects", list);
    return undefined;
  },
  async showOpenDialog(options) { return globalThis.__flowOpenDialog?.(options); },
  async showWarningMessage(message, ...rest) { (globalThis.__flowWarnings ??= []).push(message); return globalThis.__flowWarningResult?.(message, rest); },
  async showInformationMessage(message, ...rest) { (globalThis.__flowInfos ??= []).push(message); return undefined; },
  async showTextDocument() {},
};
const commands = { async executeCommand(cmd, ...args) { (globalThis.__flowCommands ??= []).push({ cmd, args }); } };
module.exports = { Uri, workspace, window, commands, ProgressLocation: { Notification: 15 }, FileType };
`;
  const flowStubs = {
    importers: `
const importer = {
  id: "rdl",
  name: "RDL",
  async probe() { return { isReport: true }; },
  async import(bytes, name) {
    (globalThis.__flowImportCalls ??= []).push(name);
    return { ir: globalThis.__flowImportIr ? globalThis.__flowImportIr() : { schemaVersion: "2", meta: { name: "imported" }, losses: [], decisions: [] } };
  },
};
module.exports = {
  listImporters: () => [importer],
  importFileFilters: () => ({ "All supported reports": ["rdl"] }),
  routeByExtension: async () => importer,
  routeByProbe: async () => undefined,
};
`,
    exporters: `
function makeExporter(id) {
  return {
    id,
    name: id,
    export(ir, options) {
      (globalThis.__flowExportCalls ??= []).push(id);
      const outcome = globalThis.__flowExportResult?.(id, ir);
      if (outcome) return outcome;
      return { ok: true, files: [{ path: "index.html", content: "<html>" + id + "</html>" }], warnings: [], errors: [] };
    },
  };
}
module.exports = {
  listExporters: () => (globalThis.__flowExporterIds ?? ["handlebars", "liquid", "razor"]).map(makeExporter),
};
`,
    irStore: `
const fs = require("node:fs");
module.exports = {
  IR_FILENAME: "report.rptstudio.json",
  workspaceRoot: () => globalThis.__flowRoot,
  async fileExists(uri) { return fs.existsSync(uri.fsPath); },
  async loadIrFrom(uri) { try { return JSON.parse(fs.readFileSync(uri.fsPath, "utf8")); } catch { return undefined; } },
  canonicalIrText: (ir) => JSON.stringify(ir, null, 2) + "\\n",
};
`,
    hostErrors: `module.exports = { showError: async (...args) => { (globalThis.__flowErrors ??= []).push(args); } };`,
    lossLedger: `module.exports = { reapplyLossDecisions: (ir) => ir };`,
    lossLedgerFile: `module.exports = { writeLossLedgerTo: async () => {} };`,
    redaction: `module.exports = { redactForLog: (value) => value };`,
    hostLog: `module.exports = { logEvent: () => {} };`,
    batchWorker: `
class BatchWorkerUnavailableError extends Error {
  constructor(message = "batch worker unavailable") { super(message); this.name = "BatchWorkerUnavailableError"; }
}
class BatchWorkerAbortedError extends Error {
  constructor(message = "batch import cancelled") { super(message); this.name = "BatchWorkerAbortedError"; }
}
class BatchWorkerTimeoutError extends Error {
  constructor(timeoutMs) { super("import timed out after " + timeoutMs + " ms (rpt-studio.batchTimeoutMs)"); this.name = "BatchWorkerTimeoutError"; this.timeoutMs = timeoutMs; }
}
class BatchImportWorker {
  constructor(options) {
    this.options = options;
    globalThis.__flowWorkerCreated = (globalThis.__flowWorkerCreated ?? 0) + 1;
  }
  async importFile(params) {
    (globalThis.__flowWorkerImports ??= []).push(params.importerId);
    if (globalThis.__flowWorkerHandler) return globalThis.__flowWorkerHandler("import", params, this);
    throw new BatchWorkerUnavailableError("worker disabled in test");
  }
  async probeImporters(params) {
    if (globalThis.__flowWorkerHandler) return globalThis.__flowWorkerHandler("probe", params, this);
    throw new BatchWorkerUnavailableError("worker disabled in test");
  }
  abortPending() {
    globalThis.__flowWorkerAborts = (globalThis.__flowWorkerAborts ?? 0) + 1;
    if (globalThis.__flowWorkerAbortPending) globalThis.__flowWorkerAbortPending();
  }
  dispose() {
    globalThis.__flowWorkerDisposed = (globalThis.__flowWorkerDisposed ?? 0) + 1;
  }
}
globalThis.__flowWorkerErrors = {
  unavailable: (message) => new BatchWorkerUnavailableError(message),
  aborted: (message) => new BatchWorkerAbortedError(message),
  timeout: (timeoutMs) => new BatchWorkerTimeoutError(timeoutMs),
};
module.exports = {
  BatchImportWorker,
  BatchWorkerAbortedError,
  BatchWorkerTimeoutError,
  BatchWorkerUnavailableError,
  isBatchWorkerSupported: () => globalThis.__flowWorkerSupported !== false,
  isWorkerImporterId: (id) => ["crystal", "rdl", "jrxml", "birt", "frx", "mrt", "repx"].includes(id),
  resolveBatchTimeoutMs: (configured, env) => globalThis.__flowTimeoutMs ?? configured ?? 30000,
};
`,
    reportset: `
module.exports = {
  batchExportRootPath: (form, rootPath) => rootPath,
  canonicalConflict: async () => undefined,
  classifyReportsetUris: () => [],
  loadReportset: async () => { throw new Error("unused"); },
  reportsetPath: (candidate) => candidate.manifest ?? candidate.root,
};
`,
  };
  const flowEntry = path.join(flowStubDir, "flow-entry.ts");
  fs.writeFileSync(
    flowEntry,
    `export { batchConvert } from ${JSON.stringify(path.join(extRoot, "src", "batch.ts"))};\n`,
    "utf8"
  );
  const flowBundle = path.join(tmp, "batchFlow.cjs");
  const stubNames = Object.keys(flowStubs);
  await esbuild.build({
    entryPoints: [flowEntry],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: flowBundle,
    logLevel: "silent",
    plugins: [
      {
        name: "flow-stubs",
        setup(build) {
          build.onResolve({ filter: /^vscode$/ }, () => ({ path: "vscode", namespace: "flow" }));
          build.onResolve(
            { filter: new RegExp(`^\\./(${stubNames.join("|")})$`) },
            (args) => ({ path: args.path.slice(2), namespace: "flow" })
          );
          build.onLoad({ filter: /.*/, namespace: "flow" }, (args) => ({
            contents: args.path === "vscode" ? flowVscodeStub : flowStubs[args.path],
            loader: "js",
          }));
        },
      },
    ],
  });
  const flowMod = requireCjs(flowBundle);
  const flowWs = path.join(tmp, "flow-workspace");
  fs.mkdirSync(flowWs, { recursive: true });
  const legacyFile = path.join(flowWs, "legacy", "a.rdl");
  fs.mkdirSync(path.dirname(legacyFile), { recursive: true });
  fs.writeFileSync(legacyFile, "<rdl/>", "utf8");
  const projectIrPath = path.join(flowWs, "imports", "a", "a.rpts");
  fs.mkdirSync(path.dirname(projectIrPath), { recursive: true });
  const fakeIr = {
    schemaVersion: "2",
    meta: { name: "a" },
    losses: [
      {
        catalogId: "loss.data.connections",
        status: "outOfScope",
        sourceRef: "x",
        occurrenceId: "o1",
        nodeIds: [],
      },
    ],
    decisions: [],
  };
  fs.writeFileSync(projectIrPath, JSON.stringify(fakeIr, null, 2) + "\n", "utf8");
  const prevRunDir = path.join(
    flowWs,
    "imports",
    "runs",
    "2026-12-23T09-00-00-000Z-convert-prev"
  );
  mod.writeRunJsonFile(prevRunDir, {
    schemaVersion: 1,
    id: "2026-12-23T09-00-00-000Z-convert-prev",
    kind: "convert",
    status: "failed",
    startedAt: "2026-12-23T09:00:00.000Z",
    finishedAt: "2026-12-23T09:01:00.000Z",
    counts: mod.emptyRunCounts(),
  });
  mod.appendEntryFile(prevRunDir, {
    source: "a.rdl",
    sourcePath: "legacy/a.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "handlebars",
    ok: true,
    target: "imports/a/export/handlebars/",
    lossCount: 1,
    losses: [{ catalogId: "loss.data.connections", status: "outOfScope", count: 1 }],
  });
  mod.appendEntryFile(prevRunDir, {
    source: "a.rdl",
    sourcePath: "legacy/a.rdl",
    kind: "convert",
    importer: "rdl",
    exporter: "liquid",
    ok: false,
    target: "imports/a/export/liquid/",
    error: "boom",
  });
  const flowUri = (fsPath) => ({
    fsPath,
    path: fsPath.replace(/\\/g, "/"),
    toString: () => `file:///${fsPath.replace(/\\/g, "/")}`,
  });
  globalThis.__flowRoot = flowUri(flowWs);
  globalThis.__flowBatchDir = "imports";
  globalThis.__flowQuickPick = (kind, items) => {
    if (kind === "source") return items.find((item) => item.mode === "files");
    if (kind === "exporters") {
      return items.filter((item) =>
        globalThis.__flowSelectedExporters.includes(item.exporter.id)
      );
    }
    if (kind === "resume") return items.find((item) => item.resume === true);
    return undefined;
  };
  globalThis.__flowOpenDialog = async () => [flowUri(legacyFile)];
  globalThis.__flowSelectedExporters = ["handlebars", "liquid"];
  globalThis.__flowExporterIds = ["handlebars", "liquid", "razor"];
  globalThis.__flowImportCalls = [];
  globalThis.__flowExportCalls = [];
  globalThis.__flowWarnings = [];
  globalThis.__flowInfos = [];
  globalThis.__flowCommands = [];
  globalThis.__flowErrors = [];
  globalThis.__flowExportResult = (id) => {
    if (id === "liquid" && globalThis.__flowFailLiquid) {
      return {
        ok: false,
        files: [],
        warnings: [],
        errors: [{ code: "E", severity: "error", message: "liquid failed" }],
      };
    }
    return undefined;
  };
  globalThis.__flowFailLiquid = true;
  await flowMod.batchConvert(flowUri(extRoot));
  check(
    "partial convert resume skips overwrite prompt and re-import; retries only the missing exporter",
    globalThis.__flowWarnings.length === 0 &&
      globalThis.__flowImportCalls.length === 0 &&
      eq(globalThis.__flowExportCalls, ["liquid"]),
    JSON.stringify({
      warnings: globalThis.__flowWarnings,
      imports: globalThis.__flowImportCalls,
      exports: globalThis.__flowExportCalls,
    })
  );
  const afterRun2 = mod.listRuns(path.join(flowWs, "imports", "runs"));
  check(
    "partial convert resume carries the resumed row and records the retried failure",
    afterRun2[0].run.status === "failed" &&
      afterRun2[0].entries.length === 2 &&
      afterRun2[0].entries.find((entry) => entry.exporter === "handlebars")?.resumed === true &&
      afterRun2[0].entries.find((entry) => entry.exporter === "handlebars")?.skipped === true &&
      afterRun2[0].entries.find((entry) => entry.exporter === "liquid")?.ok === false &&
      afterRun2[0].summary.losses === 1,
    JSON.stringify(afterRun2[0].entries)
  );
  globalThis.__flowFailLiquid = false;
  globalThis.__flowSelectedExporters = ["handlebars", "liquid", "razor"];
  globalThis.__flowExportCalls = [];
  await flowMod.batchConvert(flowUri(extRoot));
  check(
    "chained convert resume carries resumed rows and runs only missing exporters (new exporter included)",
    globalThis.__flowWarnings.length === 0 &&
      globalThis.__flowImportCalls.length === 0 &&
      eq(globalThis.__flowExportCalls, ["liquid", "razor"]),
    JSON.stringify({
      warnings: globalThis.__flowWarnings,
      imports: globalThis.__flowImportCalls,
      exports: globalThis.__flowExportCalls,
    })
  );
  const afterRun3 = mod.listRuns(path.join(flowWs, "imports", "runs"));
  const run3Entries = afterRun3[0].entries;
  const resume3 = mod.resumeSkipList(run3Entries);
  check(
    "chained convert resume completes and preserves all exporter resume keys",
    afterRun3[0].run.status === "completed" &&
      run3Entries.length === 3 &&
      run3Entries.find((entry) => entry.exporter === "handlebars")?.resumed === true &&
      run3Entries.find((entry) => entry.exporter === "liquid")?.ok === true &&
      run3Entries.find((entry) => entry.exporter === "razor")?.ok === true &&
      eq(resume3.entries, [
        mod.resumeEntryKey("convert", "legacy/a.rdl", "handlebars"),
        mod.resumeEntryKey("convert", "legacy/a.rdl", "liquid"),
        mod.resumeEntryKey("convert", "legacy/a.rdl", "razor"),
      ]),
    JSON.stringify({ entries: run3Entries, resume: resume3 })
  );
  const beforeFailureIds = new Set(
    mod.listRuns(path.join(flowWs, "imports", "runs")).map((run) => run.id)
  );
  globalThis.__flowThrowOnProgress = true;
  globalThis.__flowSelectedExporters = ["handlebars"];
  await flowMod.batchConvert(flowUri(extRoot));
  const failedRun = mod
    .listRuns(path.join(flowWs, "imports", "runs"))
    .find((run) => !beforeFailureIds.has(run.id));
  check(
    "unexpected exception finalizes the run as failed (never stuck running)",
    failedRun?.run.status === "failed" &&
      typeof failedRun?.run.finishedAt === "string" &&
      failedRun.entries.length === 0,
    JSON.stringify(failedRun?.run)
  );

  // ── batch worker isolation: success, timeout, fallback, cancel, dispose ──
  const resetWorkerGlobals = (wsPath, sourceFile) => {
    globalThis.__flowRoot = flowUri(wsPath);
    globalThis.__flowBatchDir = "imports";
    globalThis.__flowOpenDialog = async () => [flowUri(sourceFile)];
    globalThis.__flowSelectedExporters = ["handlebars"];
    globalThis.__flowExporterIds = ["handlebars"];
    globalThis.__flowImportCalls = [];
    globalThis.__flowExportCalls = [];
    globalThis.__flowWarnings = [];
    globalThis.__flowInfos = [];
    globalThis.__flowCommands = [];
    globalThis.__flowErrors = [];
    globalThis.__flowThrowOnProgress = false;
    globalThis.__flowWorkerCreated = 0;
    globalThis.__flowWorkerImports = [];
    globalThis.__flowWorkerAborts = 0;
    globalThis.__flowWorkerDisposed = 0;
    globalThis.__flowWorkerAbortPending = undefined;
    globalThis.__flowWorkerHandler = undefined;
    globalThis.__flowWorkerSupported = true;
    globalThis.__flowTokenCancel = undefined;
  };
  const makeWorkerSource = (wsPath, name) => {
    fs.mkdirSync(wsPath, { recursive: true });
    const source = path.join(wsPath, "legacy", name);
    fs.mkdirSync(path.dirname(source), { recursive: true });
    fs.writeFileSync(source, "<rdl/>", "utf8");
    return source;
  };

  const okWs = path.join(tmp, "flow-workspace-worker-ok");
  const okSource = makeWorkerSource(okWs, "w.rdl");
  resetWorkerGlobals(okWs, okSource);
  globalThis.__flowWorkerHandler = async () => ({
    ok: true,
    importerId: "rdl",
    resultJson: JSON.stringify({
      ir: { ...fakeIr, meta: { name: "from-worker" } },
      report: { source: "w.rdl" },
    }),
  });
  await flowMod.batchConvert(flowUri(extRoot));
  const okRun = mod.listRuns(path.join(okWs, "imports", "runs"))[0];
  check(
    "successful worker import is consumed directly and the worker is disposed on finish",
    okRun?.run.status === "completed" &&
      okRun.entries.length === 1 &&
      okRun.entries[0].ok === true &&
      okRun.entries[0].lossCount === 1 &&
      globalThis.__flowWorkerImports.includes("rdl") &&
      globalThis.__flowImportCalls.length === 0 &&
      globalThis.__flowWorkerDisposed >= 1,
    JSON.stringify({
      run: okRun?.run,
      entries: okRun?.entries,
      workerImports: globalThis.__flowWorkerImports,
      imports: globalThis.__flowImportCalls,
      disposed: globalThis.__flowWorkerDisposed,
    })
  );

  const timeoutWs = path.join(tmp, "flow-workspace-worker-timeout");
  const timeoutSource = makeWorkerSource(timeoutWs, "slow.rdl");
  resetWorkerGlobals(timeoutWs, timeoutSource);
  globalThis.__flowWorkerHandler = async () => {
    throw globalThis.__flowWorkerErrors.timeout(30000);
  };
  await flowMod.batchConvert(flowUri(extRoot));
  const timeoutRun = mod.listRuns(path.join(timeoutWs, "imports", "runs"))[0];
  check(
    "per-file worker timeout records an entry error, finalizes the run and never falls back in-process",
    timeoutRun?.run.status === "failed" &&
      typeof timeoutRun?.run.finishedAt === "string" &&
      timeoutRun.entries.length === 1 &&
      timeoutRun.entries[0].ok === false &&
      /timed out after 30000 ms/.test(timeoutRun.entries[0].error ?? "") &&
      globalThis.__flowImportCalls.length === 0 &&
      globalThis.__flowWorkerImports.includes("rdl") &&
      globalThis.__flowWorkerDisposed >= 1,
    JSON.stringify({
      run: timeoutRun?.run,
      entries: timeoutRun?.entries,
      workerImports: globalThis.__flowWorkerImports,
      imports: globalThis.__flowImportCalls,
      disposed: globalThis.__flowWorkerDisposed,
    })
  );

  const fallbackWs = path.join(tmp, "flow-workspace-worker-fallback");
  const fallbackSource = makeWorkerSource(fallbackWs, "mock.rdl");
  resetWorkerGlobals(fallbackWs, fallbackSource);
  globalThis.__flowWorkerHandler = async () => {
    throw globalThis.__flowWorkerErrors.unavailable("synthetic worker unavailable");
  };
  await flowMod.batchConvert(flowUri(extRoot));
  const fallbackRun = mod.listRuns(path.join(fallbackWs, "imports", "runs"))[0];
  check(
    "unavailable worker falls back to the in-process importer and completes",
    fallbackRun?.run.status === "completed" &&
      fallbackRun.entries.length === 1 &&
      fallbackRun.entries[0].ok === true &&
      globalThis.__flowImportCalls.length === 1 &&
      globalThis.__flowWorkerDisposed >= 1,
    JSON.stringify({
      run: fallbackRun?.run,
      entries: fallbackRun?.entries,
      imports: globalThis.__flowImportCalls,
      disposed: globalThis.__flowWorkerDisposed,
    })
  );

  const cancelWs = path.join(tmp, "flow-workspace-worker-cancel");
  const cancelSource = makeWorkerSource(cancelWs, "cancel.rdl");
  resetWorkerGlobals(cancelWs, cancelSource);
  globalThis.__flowWorkerHandler = () =>
    new Promise((_resolve, reject) => {
      globalThis.__flowWorkerAbortPending = () =>
        reject(globalThis.__flowWorkerErrors.aborted());
      setTimeout(() => globalThis.__flowTokenCancel?.(), 15);
    });
  await flowMod.batchConvert(flowUri(extRoot));
  const cancelRun = mod.listRuns(path.join(cancelWs, "imports", "runs"))[0];
  check(
    "cancel during a worker import aborts the worker, records cancelled and disposes",
    cancelRun?.run.status === "cancelled" &&
      cancelRun.run.cancelled === true &&
      typeof cancelRun.run.finishedAt === "string" &&
      cancelRun.entries.length === 0 &&
      globalThis.__flowWorkerAborts >= 1 &&
      globalThis.__flowWorkerDisposed >= 1 &&
      globalThis.__flowImportCalls.length === 0,
    JSON.stringify({
      run: cancelRun?.run,
      entries: cancelRun?.entries,
      aborts: globalThis.__flowWorkerAborts,
      disposed: globalThis.__flowWorkerDisposed,
    })
  );

  for (const key of [
    "__flowRoot",
    "__flowBatchDir",
    "__flowQuickPick",
    "__flowOpenDialog",
    "__flowSelectedExporters",
    "__flowExporterIds",
    "__flowImportCalls",
    "__flowExportCalls",
    "__flowWarnings",
    "__flowInfos",
    "__flowCommands",
    "__flowErrors",
    "__flowExportResult",
    "__flowFailLiquid",
    "__flowThrowOnProgress",
    "__flowTokenCancel",
    "__flowWorkerCreated",
    "__flowWorkerImports",
    "__flowWorkerAborts",
    "__flowWorkerDisposed",
    "__flowWorkerAbortPending",
    "__flowWorkerHandler",
    "__flowWorkerSupported",
    "__flowWorkerErrors",
  ]) {
    delete globalThis[key];
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}

console.log(failed === 0 ? "\nBATCH RUN GREEN" : `\nBATCH RUN: ${failed} check(s) FAILED`);
process.exit(failed === 0 ? 0 : 1);
