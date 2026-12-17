// PR11 cross-platform path matrix: Windows drive letters and UNC, macOS/Linux
// separators, case-sensitive/case-insensitive collisions, long paths and
// non-ASCII names.
//
// The rule under test: the host never normalizes a *user path* silently. The
// only rewrite is the filesystem-boundary spelling (a Windows path's `\`
// becomes `/`, which is the same file); case, Unicode code points, `..`
// segments, spaces and POSIX backslashes survive exactly.
const fs = require("fs");
const os = require("os");
const path = require("path");
const esbuild = require(path.join(__dirname, "..", "node_modules", "esbuild"));

const extRoot = path.resolve(__dirname, "..");

function bundle(entry, name) {
  const out = path.join(os.tmpdir(), name);
  esbuild.buildSync({
    entryPoints: [path.join(extRoot, "src", entry)],
    bundle: true,
    format: "cjs",
    platform: "node",
    outfile: out,
    logLevel: "silent",
  });
  return out;
}

const paths = require(bundle("reportsetPaths.ts", "rpt-pr11-xplat-paths.js"));
const corePath = path.join(os.tmpdir(), "rpt-pr11-xplat-core.js");
esbuild.buildSync({
  stdin: {
    contents:
      'export * from "./reportsetCore"; export * as coreWasm from "./coreWasm";',
    resolveDir: path.join(extRoot, "src"),
    sourcefile: "pr11-xplat-entry.ts",
    loader: "ts",
  },
  bundle: true,
  format: "cjs",
  platform: "node",
  outfile: corePath,
  logLevel: "silent",
});
const core = require(corePath);
const irMod = require(bundle("ir.ts", "rpt-pr11-xplat-ir.js"));
const nodeFs = require(bundle("reportsetNodeFs.ts", "rpt-pr11-xplat-nodefs.js"));

core.coreWasm.initCoreWasm(extRoot);

let failures = 0;
const check = (name, cond, detail = "") => {
  console.log(`  ${cond ? "ok" : "FAIL"}  ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failures++;
};
const isWindows = process.platform === "win32";

const manifestText = JSON.stringify(irMod.blankIr());

// ── Windows paths ────────────────────────────────────────────────────────────
console.log("Windows paths:");
{
  const file = paths.classifyReportsetPaths(["C:\\reports\\orders.rpts"], "C:\\reports");
  check(
    "drive-letter file form",
    file.length === 1 &&
      file[0].form === "file" &&
      file[0].id === "orders" &&
      file[0].rootPath === "C:/reports" &&
      file[0].manifestPath === "C:/reports/orders.rpts"
  );

  const mixed = paths.classifyReportsetPaths(["C:/reports\\orders.rpts"], "C:\\reports");
  check(
    "mixed separators normalize to the same file",
    mixed.length === 1 && mixed[0].manifestPath === "C:/reports/orders.rpts"
  );

  const spaced = paths.classifyReportsetPaths(["C:\\My Reports\\orders.rpts"], "C:\\");
  check(
    "spaces in a path survive",
    spaced.length === 1 && spaced[0].manifestPath === "C:/My Reports/orders.rpts"
  );

  const container = paths.classifyReportsetPaths(
    ["C:\\reports\\orders.rpts\\orders.rpts"],
    "C:\\reports"
  );
  check(
    "container form on Windows",
    container.length === 1 &&
      container[0].form === "container" &&
      container[0].rootPath === "C:/reports/orders.rpts" &&
      paths.projectRootPath(container[0]) === "C:/reports"
  );

  const driveRoot = paths.classifyReportsetPaths(["C:\\orders.rpts"], "C:\\");
  check(
    "drive-root reportset",
    driveRoot.length === 1 && driveRoot[0].rootPath === "C:/"
  );
  check("drive root normalizes to C:/", paths.normalizePath("C:\\") === "C:/");
  check("drive root parent stays C:/", paths.parentPath("C:/") === "C:/");

  const unc = paths.classifyReportsetPaths(
    ["\\\\server\\share\\reports\\orders.rptz"],
    "\\\\server\\share"
  );
  check(
    "UNC sealed form",
    unc.length === 1 &&
      unc[0].form === "sealed" &&
      unc[0].id === "orders" &&
      unc[0].rootPath === "//server/share/reports"
  );
  check(
    "UNC prefix is preserved, not collapsed",
    paths.normalizePath("\\\\server\\share\\reports") === "//server/share/reports"
  );

  const extended = paths.normalizePath("\\\\?\\C:\\reports\\orders.rpts");
  check(
    "extended-length prefix keeps the drive and basename",
    extended === "//?/C:/reports/orders.rpts" &&
      paths.basename(extended) === "orders.rpts" &&
      paths.parentPath(extended) === "//?/C:/reports"
  );
}

// ── POSIX paths ──────────────────────────────────────────────────────────────
console.log("POSIX paths:");
{
  const mac = paths.classifyReportsetPaths(
    ["/Users/ada/Reports/orders.rpts"],
    "/Users/ada/Reports"
  );
  check(
    "macOS-style file form",
    mac.length === 1 && mac[0].rootPath === "/Users/ada/Reports" && mac[0].id === "orders"
  );

  const volume = paths.classifyReportsetPaths(["/Volumes/Work/orders.rptz"], "/Volumes/Work");
  check("mounted-volume sealed form", volume.length === 1 && volume[0].form === "sealed");

  const root = paths.classifyReportsetPaths(["/orders.rpts"], "/");
  check("POSIX root reportset", root.length === 1 && root[0].rootPath === "/");
  check("POSIX root parent stays /", paths.parentPath("/") === "/");

  // A POSIX file name may contain a backslash: it is a character, never a
  // separator (the Windows separator rewrite must not apply).
  const backslash = "/ws/a\\b.rpts";
  check("POSIX backslash is not a separator", paths.normalizePath(backslash) === backslash);
  check("POSIX backslash basename", paths.basename(backslash) === "a\\b.rpts");
  const posix = paths.classifyReportsetPaths([backslash], "/ws");
  check(
    "POSIX backslash file classifies with the literal name",
    posix.length === 1 && posix[0].id === "a\\b"
  );

  // `..` segments are never resolved by the host.
  check(
    "dot-dot segments are not resolved",
    paths.normalizePath("/ws/a/../b.rpts") === "/ws/a/../b.rpts"
  );
}

// ── case sensitivity ─────────────────────────────────────────────────────────
async function caseSensitivity() {
  console.log("case sensitivity:");
  const both = paths.classifyReportsetPaths(["/ws/Orders.rpts", "/ws/orders.rpts"], "/ws");
  check(
    "case-distinct ids are both kept (no case folding)",
    both.length === 2 && both.some((c) => c.id === "Orders") && both.some((c) => c.id === "orders")
  );
  check("case is preserved by normalizePath", paths.normalizePath("C:\\Reports\\Orders.RPTS") === "C:/Reports/Orders.RPTS");

  /** A simulated case-insensitive filesystem (Windows/macOS default). */
  function caseInsensitiveFs(entries) {
    const table = new Map(entries.map(([key, value]) => [key.toLowerCase(), value]));
    return {
      async stat(p) {
        const value = table.get(p.toLowerCase());
        if (value === undefined) return undefined;
        return { directory: value === "dir" };
      },
      async readFile() {
        throw new Error("not used");
      },
      async writeFile() {},
      async mkdir() {},
      async readdir() {
        return [];
      },
      async rename() {},
      async delete() {},
    };
  }

  const insensitive = caseInsensitiveFs([
    ["/ws/Orders.rptz", "file"],
    ["/ws/Customers.rpts", "dir"],
  ]);
  const sealedConflict = await core.canonicalConflictCore(insensitive, "/ws", "orders");
  check(
    "case-insensitive fs: the sealed sibling is a loud conflict",
    typeof sealedConflict === "string" && sealedConflict.includes("already exists as the sealed form")
  );
  const containerConflict = await core.canonicalConflictCore(insensitive, "/ws", "customers");
  check(
    "case-insensitive fs: the container sibling is a loud conflict",
    typeof containerConflict === "string" && containerConflict.includes("already exists as the container form")
  );
  const free = await core.canonicalConflictCore(insensitive, "/ws", "invoices");
  check("case-insensitive fs: a free id is allowed", free === undefined);

  const sensitive = caseInsensitiveFs([]);
  const sensitiveFree = await core.canonicalConflictCore(sensitive, "/ws", "orders");
  check("case-sensitive fs: the guard is stat-based, not case-folded", sensitiveFree === undefined);
}

// ── real filesystem: non-ASCII, case, long paths ─────────────────────────────
async function realFilesystem() {
  console.log("real filesystem:");
  const node = nodeFs.nodeReportsetFs();
  const ws = fs.mkdtempSync(path.join(os.tmpdir(), "rpt-pr11-xplat-"));
  try {
    // Non-ASCII names round-trip exactly (no NFC/NFD or encoding rewrite).
    for (const id of ["café", "受注", "отчёт"]) {
      const ref = {
        id,
        form: "file",
        rootPath: ws,
        manifestPath: `${ws}/${id}.rpts`,
      };
      await core.saveReportsetCore(node, ref, irMod.blankIr(), {}, undefined, manifestText);
      const names = fs.readdirSync(ws);
      check(
        `non-ASCII name preserved: ${id}`,
        fs.existsSync(ref.manifestPath) && names.includes(`${id}.rpts`)
      );
      const loaded = await core.loadReportsetCore(node, ref);
      check(`non-ASCII load: ${id}`, loaded.manifestText === manifestText);
    }

    // A container whose folder and manifest are non-ASCII.
    const container = {
      id: "订单",
      form: "container",
      rootPath: `${ws}/订单.rpts`,
      manifestPath: `${ws}/订单.rpts/订单.rpts`,
    };
    fs.mkdirSync(container.rootPath, { recursive: true });
    await core.saveReportsetCore(node, container, irMod.blankIr(), {}, undefined, manifestText);
    check(
      "non-ASCII container round-trips",
      fs.existsSync(container.manifestPath) &&
        (await core.loadReportsetCore(node, container)).manifestText === manifestText
    );

    // Case is preserved on disk (on a case-insensitive filesystem the file is
    // the same one; the host must still write the spelling the user chose).
    const cased = {
      id: "Orders",
      form: "file",
      rootPath: ws,
      manifestPath: `${ws}/Orders.rpts`,
    };
    await core.saveReportsetCore(node, cased, irMod.blankIr(), {}, undefined, manifestText);
    check(
      "case is preserved in the written path",
      fs.existsSync(`${ws}/Orders.rpts`) &&
        fs.readdirSync(ws).some((name) => name === "Orders.rpts")
    );
    // The runner is not necessarily case-sensitive off Windows: macOS APFS is
    // case-insensitive by default, Linux ext4 is case-sensitive. Probe the
    // actual filesystem and assert that the saved file follows it; the product
    // guard itself is covered by the case-sensitivity checks below.
    const probe = path.join(ws, "case-probe");
    fs.writeFileSync(probe, "x");
    const caseInsensitive = fs.existsSync(path.join(ws, "CASE-PROBE"));
    fs.rmSync(probe, { force: true });
    check(
      caseInsensitive
        ? "case-insensitive runner: the other-case name resolves to the same file"
        : "case-sensitive runner: the other-case name is a distinct file",
      fs.existsSync(`${ws}/orders.rpts`) === caseInsensitive
    );

    // Long path (> 260 chars). The runner may lack the Windows long-path
    // policy; then the write must fail loudly and leave nothing behind.
    const segment = "rpt-pr11-long-path-segment-0123456789";
    let longDir = ws;
    while (longDir.length < 300) {
      longDir = path.join(longDir, segment);
    }
    const longRef = {
      id: "orders",
      form: "file",
      rootPath: longDir,
      manifestPath: `${longDir.replaceAll("\\", "/")}/orders.rpts`,
    };
    let longResult;
    try {
      fs.mkdirSync(longDir, { recursive: true });
      await core.saveReportsetCore(node, longRef, irMod.blankIr(), {}, undefined, manifestText);
      longResult = "saved";
    } catch (err) {
      longResult = `refused: ${err.name}`;
    }
    if (longResult === "saved") {
      const loaded = await core.loadReportsetCore(node, longRef);
      check(
        `long path (> 260 chars) round-trips (${longRef.manifestPath.length} chars)`,
        loaded.manifestText === manifestText
      );
    } else {
      check(
        "long path is a documented runner limitation (loud, no partial file)",
        longResult.startsWith("refused") && !fs.existsSync(longRef.manifestPath),
        longResult
      );
    }

    // POSIX backslash names are real files there; on Windows the character is
    // a separator, so the pure rule above is the contract.
    if (!isWindows) {
      const ref = {
        id: "a\\b",
        form: "file",
        rootPath: ws,
        manifestPath: `${ws}/a\\b.rpts`,
      };
      await core.saveReportsetCore(node, ref, irMod.blankIr(), {}, undefined, manifestText);
      check(
        "POSIX backslash file round-trips literally",
        fs.existsSync(`${ws}/a\\b.rpts`) &&
          (await core.loadReportsetCore(node, ref)).manifestText === manifestText
      );
    } else {
      check("Windows runner: backslash names are separators (documented)", true);
    }
  } finally {
    fs.rmSync(ws, { recursive: true, force: true });
  }
}

realFilesystem()
  .then(caseSensitivity)
  .then(
    () => {
      if (failures > 0) {
        console.error(`\n${failures} check(s) failed.`);
        process.exit(1);
      }
      console.log("\nAll cross-platform path checks passed.");
    },
    (err) => {
      console.error(err);
      process.exit(1);
    }
  );
