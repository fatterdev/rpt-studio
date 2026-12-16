// UI smoke driver (D020 host surfaces). Launches a real VS Code Extension
// Development Host with Playwright-core, drives the workbench, the command
// palette, QuickPick, notifications, the canvas webview and the preview webview.
//
// Local: `npm run test:ui` (Windows/macOS) or `xvfb-run -a npm run test:ui`
// (Linux). `VSCODE_EXECUTABLE` skips the download; otherwise
// @vscode/test-electron fetches VSCODE_VERSION (default 1.151.0).
import { _electron as electron } from "playwright-core";
import { downloadAndUnzipVSCode } from "@vscode/test-electron";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..", "..");
const extensionRoot = path.join(repoRoot, "extension");
const sample = path.join(repoRoot, "samples", "blank", "report.rpts");
const runtimeWasmPath = path.join(extensionRoot, "vendor", "rpt-runtime", "rpt-runtime.js");
const require = createRequire(import.meta.url);
const MOD = process.platform === "darwin" ? "Meta" : "Control";
const KEEP = process.env.UI_SMOKE_KEEP === "1";

let failed = 0;
function check(name, cond, detail = "") {
  console.log(`${cond ? "PASS" : "FAIL"} - ${name}${detail ? ` (${detail})` : ""}`);
  if (!cond) failed++;
}

function assertArtifacts() {
  const required = [
    path.join(extensionRoot, "dist", "extension.js"),
    path.join(extensionRoot, "vendor", "rpt-runtime", "package.json"),
    path.join(extensionRoot, "webview", "dist", "designer.js"),
    path.join(extensionRoot, "runtime", "dist", "rpt-runtime.wasm"),
    sample,
  ];
  const missing = required.filter((file) => !fs.existsSync(file));
  if (missing.length) {
    throw new Error(
      `UI smoke needs a built extension. Missing:\n${missing.join("\n")}\n` +
        "Run: npm run build:wasm && npm run build:wasm:web && npm run compile"
    );
  }
}

async function resolveVSCode() {
  if (process.env.VSCODE_EXECUTABLE) {
    return process.env.VSCODE_EXECUTABLE;
  }
  if (process.platform === "linux" && !process.env.DISPLAY) {
    throw new Error("Linux needs a display: run `xvfb-run -a npm run test:ui`.");
  }
  const version = process.env.VSCODE_VERSION ?? "1.151.0";
  console.log(`[ui-smoke] downloading VS Code ${version}…`);
  return downloadAndUnzipVSCode(version);
}

function readSampleIr() {
  return JSON.parse(fs.readFileSync(sample, "utf8"));
}

function migratedSample() {
  const wasm = require(runtimeWasmPath);
  return JSON.parse(wasm.migrate_report(fs.readFileSync(sample, "utf8"))).ir;
}

async function launch(scenario, vscode, prepare) {
  const runRoot = fs.mkdtempSync(path.join(os.tmpdir(), `rpt-ui-${scenario}-`));
  const target = path.join(runRoot, "workspace");
  fs.mkdirSync(target, { recursive: true });
  prepare?.(target);
  const args = [
    `--user-data-dir=${path.join(runRoot, "ud")}`,
    `--extensions-dir=${path.join(runRoot, "ext")}`,
    "--disable-workspace-trust",
    "--skip-welcome",
    "--skip-release-notes",
    "--locale=en",
    ...(process.platform === "linux"
      ? ["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage"]
      : []),
    `--extensionDevelopmentPath=${extensionRoot}`,
    target,
  ];
  const app = await electron.launch({
    executablePath: vscode,
    args,
    timeout: 60_000,
  });
  const win = await app.firstWindow({ timeout: 60_000 });
  await win.waitForTimeout(5_000);
  return { app, win, runRoot, workspace: target };
}

async function close(ctx, ok) {
  await ctx.app.close().catch(() => undefined);
  if (ok || !KEEP) {
    fs.rmSync(ctx.runRoot, { recursive: true, force: true });
  } else {
    console.log(`[ui-smoke] kept failed profile: ${ctx.runRoot}`);
  }
}

async function runCommand(win, text) {
  await win.keyboard.press(`${MOD}+Shift+P`);
  await win.waitForTimeout(500);
  await win.keyboard.type(text);
  await win.waitForTimeout(700);
  const row = win
    .locator(".quick-input-widget:visible .quick-input-list .monaco-list-row")
    .filter({ hasText: text })
    .first();
  if (await row.count()) {
    await row.click({ force: true });
  } else {
    await win.keyboard.press("Enter");
  }
  await win.waitForTimeout(1_500);
}

async function quickText(win) {
  return (await win
    .locator(".quick-input-widget:visible .quick-input-list")
    .innerText()
    .catch(() => ""))
    .replace(/\s+/g, " ")
    .trim();
}

async function acceptFirst(win) {
  const input = win.locator(".quick-input-widget:visible .quick-input-box input");
  if (await input.count()) {
    await input.click();
    await win.waitForTimeout(200);
    await input.press("Enter");
    return true;
  }
  return false;
}

async function notifications(win) {
  const toasts = win.locator(".notification-toast");
  const out = [];
  for (let i = 0; i < (await toasts.count()); i++) {
    out.push((await toasts.nth(i).innerText().catch(() => "")).replace(/\s+/g, " ").trim());
  }
  return out;
}

async function openFile(win, name) {
  await win.keyboard.press(`${MOD}+P`);
  await win.waitForTimeout(400);
  await win.keyboard.type(name);
  await win.waitForTimeout(400);
  await win.keyboard.press("Enter");
  await win.waitForTimeout(4_000);
}

async function frameWith(win, needles) {
  for (const frame of win.frames()) {
    const body = (await frame.locator("body").innerText().catch(() => "")).replace(/\s+/g, " ");
    if (needles.every((needle) => body.includes(needle))) {
      return frame;
    }
  }
  return undefined;
}

function copySample(workspace, name) {
  fs.copyFileSync(sample, path.join(workspace, name));
}

function makeWarnFixture(workspace) {
  const ir = migratedSample();
  ir.meta.name = "Warn fixture";
  ir.document.children.push({
    id: "missingField",
    kind: "field",
    data: { fieldPath: "data.missing" },
  });
  fs.writeFileSync(path.join(workspace, "warn.rpts"), `${JSON.stringify(ir, null, 2)}\n`);
}

function makeManyReports(workspace, count) {
  const base = migratedSample();
  for (let i = 1; i <= count; i++) {
    const ir = JSON.parse(JSON.stringify(base));
    ir.meta.name = `Report ${String(i).padStart(2, "0")}`;
    fs.writeFileSync(
      path.join(workspace, `r${String(i).padStart(2, "0")}.rpts`),
      `${JSON.stringify(ir, null, 2)}\n`
    );
  }
}

async function editTitleInProps(win) {
  const rpt = win
    .locator(".activitybar .action-item")
    .filter({ has: win.locator('.action-label[aria-label^="rpt-studio"]') })
    .first();
  await rpt.click();
  await win.waitForTimeout(700);
  const row = win.locator(".monaco-list-row").filter({ hasText: 'Text — "Invoice"' }).first();
  check("outline Text row is present", (await row.count()) > 0);
  if (!(await row.count())) {
    return;
  }
  await row.click();
  await win.waitForTimeout(1_200);
  const props = await frameWith(win, ["CONTENT"]);
  check("Props webview is present", !!props);
  if (!props) {
    return;
  }
  const input = props.locator('input[type="text"]').first();
  check("Props text input shows the current title", (await input.inputValue()) === "Invoice");
  await input.fill("Invoice!");
  await win.waitForTimeout(600);
  await input.press("Tab");
  await win.waitForTimeout(1_000);
  const tab = (await win.locator(".tab").first().getAttribute("class")) ?? "";
  check("the custom editor is dirty after the Props edit", tab.includes("dirty"));
}

async function saveDirtyBuildAll(win, label) {
  await win.locator(".activitybar .action-item").first().click();
  await win.waitForTimeout(300);
  await runCommand(win, "rpt-studio: Build All Reportsets");
  const prompt = await quickText(win);
  check(
    `${label}: Build All lists the dirty file`,
    prompt.includes("Save and Build") && prompt.includes(label),
    prompt.slice(0, 250)
  );
  await acceptFirst(win);
  await win.waitForTimeout(3_500);
  const target = await quickText(win);
  check(`${label}: target picker follows the save`, target.includes("HTML"), target.slice(0, 200));
  await acceptFirst(win);
  await win.waitForTimeout(5_000);
}

// ---------------------------------------------------------------------------
// Scenarios
// ---------------------------------------------------------------------------

async function scenarioAuthoring(vscode) {
  const ctx = await launch("authoring", vscode, (workspace) => {
    copySample(workspace, "report.rpts");
    fs.writeFileSync(path.join(workspace, "notes.txt"), "notes\n");
  });
  try {
    const { win, workspace } = ctx;
    await openFile(win, "report.rpts");

    await win.locator(".activitybar .action-item").first().click();
    await win.waitForTimeout(300);
    await runCommand(win, "rpt-studio: Build All Reportsets");
    await acceptFirst(win);
    await win.waitForTimeout(5_000);
    check("clean Build All writes the site", fs.existsSync(path.join(workspace, "export", "site")));
    check(
      "clean Build All writes the index",
      fs.existsSync(path.join(workspace, "export", "site", "index.html"))
    );
    const cleanToasts = await notifications(win);
    check(
      "clean Build All reports the summary",
      cleanToasts.some((text) => /build-all/.test(text) && /1 built/.test(text)),
      cleanToasts.join(" | ").slice(0, 250)
    );

    await runCommand(win, "rpt-studio: Bundle Runtime (deployable client HTML)");
    await win.waitForTimeout(4_000);
    const runtime = path.join(workspace, "export", "runtime");
    for (const file of [
      "template.rpts",
      "template.rptz",
      "assets.json",
      "index.html",
      "README.md",
      "paged.polyfill.js",
    ]) {
      check(`bundle writes ${file}`, fs.existsSync(path.join(runtime, file)));
    }

    await runCommand(win, "rpt-studio: Verify Runtime Bundle");
    await win.waitForTimeout(4_000);
    const verifyToasts = await notifications(win);
    check(
      "Verify Runtime Bundle reports a successful render",
      verifyToasts.some((text) => /runtime bundle OK/.test(text)),
      verifyToasts.join(" | ").slice(0, 300)
    );

    await openFile(win, "notes.txt");
    await win.keyboard.type("x");
    await win.waitForTimeout(700);
    await win.locator(".activitybar .action-item").first().click();
    await win.waitForTimeout(300);
    await runCommand(win, "rpt-studio: Build All Reportsets");
    const dirty = await quickText(win);
    check(
      "dirty text editor: prompt lists the file",
      dirty.includes("Save and Build") && dirty.includes("notes.txt"),
      dirty.slice(0, 250)
    );
    await acceptFirst(win);
    await win.waitForTimeout(2_000);
    const target = await quickText(win);
    check("dirty text editor: target picker follows the save", target.includes("HTML"), target.slice(0, 200));
    await acceptFirst(win);
    await win.waitForTimeout(5_000);
    check(
      "dirty text editor: the file is saved",
      fs.readFileSync(path.join(workspace, "notes.txt"), "utf8").includes("x")
    );

    await runCommand(win, "rpt-studio: Preview (Paged.js)");
    await win.waitForTimeout(5_000);
    const preview = await frameWith(win, ["Logs", "Print"]);
    check("preview webview is present", !!preview);
    if (preview) {
      const logsTab = preview.getByText("Logs", { exact: false }).first();
      check("preview Logs tab is present", (await logsTab.count()) > 0);
      if (await logsTab.count()) {
        await logsTab.click();
        await win.waitForTimeout(1_000);
        const body = (await preview.locator("body").innerText().catch(() => "")).replace(/\s+/g, " ");
        check(
          "preview Logs shows stage entries",
          /load|validate|resolve|render|paginate|pdf/i.test(body),
          body.slice(0, 300)
        );
      }
    }
  } finally {
    await close(ctx, failed === 0);
  }
}

async function scenarioProps(vscode) {
  const ctx = await launch("props", vscode, (workspace) => copySample(workspace, "blank.rpts"));
  try {
    const { win, workspace } = ctx;
    await openFile(win, "blank.rpts");
    await editTitleInProps(win);
    await saveDirtyBuildAll(win, "blank.rpts");
    const manifest = path.join(workspace, "blank.rpts");
    check(
      "custom-editor Props edit is persisted",
      fs.readFileSync(manifest, "utf8").includes("Invoice!"),
      `${fs.statSync(manifest).size} bytes`
    );
    check("custom-editor Build All writes the site", fs.existsSync(path.join(workspace, "export", "site")));
  } finally {
    await close(ctx, failed === 0);
  }
}

async function scenarioLegacy(vscode) {
  const ctx = await launch("legacy", vscode, (workspace) => copySample(workspace, "report.rpts"));
  try {
    const { win, workspace } = ctx;
    await openFile(win, "report.rpts");
    await editTitleInProps(win);
    await saveDirtyBuildAll(win, "report.rpts");
    const canonical = path.join(workspace, "workspace.rpts");
    check("legacy save promotes to the canonical file", fs.existsSync(canonical));
    check(
      "the promoted canonical file carries the edit",
      fs.existsSync(canonical) && fs.readFileSync(canonical, "utf8").includes("Invoice!"),
      fs.existsSync(canonical) ? `${fs.statSync(canonical).size} bytes` : "missing"
    );
    check("legacy promotion Build All writes the site", fs.existsSync(path.join(workspace, "export", "site")));
  } finally {
    await close(ctx, failed === 0);
  }
}

async function scenarioWarn(vscode) {
  const ctx = await launch("warn", vscode, makeWarnFixture);
  try {
    const { win } = ctx;
    await openFile(win, "warn.rpts");
    await win.locator(".activitybar .action-item").first().click();
    await win.waitForTimeout(300);
    await runCommand(win, "rpt-studio: Preview (Paged.js)");
    await win.waitForTimeout(5_000);
    const preview = await frameWith(win, ["Logs", "Print"]);
    check("warning preview is present", !!preview);
    if (!preview) {
      return;
    }
    await preview.getByText("Logs", { exact: false }).first().click();
    await win.waitForTimeout(1_000);
    const body = (await preview.locator("body").innerText().catch(() => "")).replace(/\s+/g, " ");
    check("preview Logs shows value.missing", /value\.missing/.test(body), body.slice(0, 350));
    check("preview Logs names the missing field", /missingField/.test(body));
    const go = preview.getByText("Go to block", { exact: false }).first();
    check("Go to block is offered", (await go.count()) > 0);
    if (await go.count()) {
      await go.click();
      await win.waitForTimeout(2_000);
      const selected = await frameWith(win, ["Selected:", "missingField"]);
      check("Go to block selects the field on the canvas", !!selected);
    }
  } finally {
    await close(ctx, failed === 0);
  }
}

async function scenarioCancel(vscode) {
  const ctx = await launch("cancel", vscode, (workspace) => makeManyReports(workspace, 60));
  try {
    const { win, workspace } = ctx;
    await win.locator(".activitybar .action-item").first().click();
    await win.waitForTimeout(300);
    await runCommand(win, "rpt-studio: Build All Reportsets");
    const target = await quickText(win);
    check("cancel scenario: target picker is present", target.includes("HTML"), target.slice(0, 200));
    await acceptFirst(win);
    let cancelled = false;
    for (let i = 0; i < 50; i++) {
      const toasts = win.locator(".notification-toast");
      for (let j = 0; j < (await toasts.count()); j++) {
        const toast = toasts.nth(j);
        const text = (await toast.innerText().catch(() => "")).replace(/\s+/g, " ");
        if (/Building reportsets/.test(text)) {
          const cancel = toast.locator(".monaco-button").filter({ hasText: /^Cancel$/ }).first();
          if (await cancel.count()) {
            await cancel.click();
            cancelled = true;
            break;
          }
        }
      }
      if (cancelled) break;
      await win.waitForTimeout(150);
    }
    check("progress notification offers Cancel", cancelled);
    await win.waitForTimeout(3_000);
    const toasts = await notifications(win);
    check(
      "cancel summary reports the partial build",
      toasts.some((text) => /build cancelled/.test(text) && /not built/.test(text)),
      toasts.join(" | ").slice(0, 300)
    );
    const site = path.join(workspace, "export", "site");
    if (fs.existsSync(site)) {
      const entries = fs.readdirSync(site);
      check("cancelled site keeps only the built reports", entries.length > 1 && entries.length < 61, `${entries.length} entries`);
    }
  } finally {
    await close(ctx, failed === 0);
  }
}

const scenarios = {
  authoring: scenarioAuthoring,
  props: scenarioProps,
  legacy: scenarioLegacy,
  warn: scenarioWarn,
  cancel: scenarioCancel,
};

async function main() {
  assertArtifacts();
  const requested = process.argv
    .filter((arg) => arg.startsWith("--scenario="))
    .map((arg) => arg.slice("--scenario=".length));
  const names = requested.length ? requested : Object.keys(scenarios);
  for (const name of names) {
    if (!scenarios[name]) {
      throw new Error(`unknown scenario "${name}"; choose ${Object.keys(scenarios).join(", ")}`);
    }
  }
  const vscode = await resolveVSCode();
  console.log(`[ui-smoke] VS Code: ${vscode}`);
  for (const name of names) {
    console.log(`\n=== ${name} ===`);
    const before = failed;
    try {
      await scenarios[name](vscode);
    } catch (err) {
      failed++;
      console.error(`[ui-smoke] ${name} threw: ${err instanceof Error ? err.message : String(err)}`);
    }
    console.log(`[ui-smoke] ${name}: ${failed === before ? "ok" : "failed"}`);
  }
  console.log(`\n[ui-smoke] ${failed === 0 ? "all scenarios passed" : `${failed} failure(s)`}`);
  if (failed > 0) {
    process.exit(1);
  }
}

await main();
