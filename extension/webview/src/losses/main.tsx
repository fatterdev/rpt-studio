// Loss ledger panel (D014 / WP12, D017 / WP30): the open IR's `losses[]` with
// status / catalog / importer filters, a jump to the hinted node when it still
// exists (the hint may dangle — never an error), and the capability-backed
// fixes. WP30 turns each fix into a guided form (binding, visibility, format,
// group key, chart, crosstab, barcode, parameter) with the raw JSON patch as a
// fallback; provenance and explanations are plain language. The host applies
// every edit; this view only posts messages.
import { useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { IrLossDecision, IrLossEntry, ProjectIR } from "../../../src/ir";
import {
  LossFilters,
  LossPatch,
  canonicalJson,
  catalogOptions,
  decisionState,
  defaultLossPatch,
  filterLossEntries,
  findNodeAnywhere,
  lossImporter,
  patchKindForCatalog,
} from "../../../src/lossLedger";
import {
  decisionStateLabel,
  lossCatalogCopy,
  lossOutOfScopeReason,
  lossOutOfScopeReasonSource,
  lossProvenance,
  lossStatusHelp,
  lossStatusLabel,
} from "../../../src/lossCopy";
import {
  LossFormValue,
  buildLossPatch,
  lossFormDef,
  lossFormValues,
  lossPatchJson,
  lossPatchTarget,
} from "../../../src/lossPatchForm";
import { resolveLocale, type Locale } from "../../../src/i18n";
import { setLossesLocale, t } from "./strings";
import "../shared/tokens.css";
import "./styles.css";

declare function acquireVsCodeApi(): {
  postMessage(message: unknown): void;
};
const vscode = acquireVsCodeApi();

interface HostMessage {
  type: "losses" | "resolveResult";
  ir?: ProjectIR | null;
  ok?: boolean;
  error?: string;
  /** UI locale (D017 / WP31). */
  locale?: string;
}

const ALL: LossFilters = { status: "all", catalogId: "all", importer: "all" };

function App() {
  const [ir, setIr] = useState<ProjectIR | null>(null);
  const [locale, setLocale] = useState<Locale>(() =>
    resolveLocale(typeof navigator === "undefined" ? "en" : navigator.language)
  );
  const [filters, setFilters] = useState<LossFilters>(ALL);
  const [editing, setEditing] = useState<string | null>(null);
  const [mode, setMode] = useState<"form" | "json">("form");
  const [values, setValues] = useState<Record<string, LossFormValue>>({});
  const [basePatch, setBasePatch] = useState<LossPatch | null>(null);
  const [patchText, setPatchText] = useState("");
  const [patchError, setPatchError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const msg = event.data as HostMessage;
      if (msg.locale) {
        setLossesLocale(msg.locale);
        setLocale(resolveLocale(msg.locale));
        document.documentElement.lang = msg.locale;
      }
      if (msg.type === "losses") {
        const next = msg.ir ?? null;
        setIr(next);
        setFilters((prev) => {
          if (!next) {
            return ALL;
          }
          const catalogs = new Set((next.losses ?? []).map((entry) => entry.catalogId));
          return {
            status: prev.status,
            catalogId:
              prev.catalogId === "all" || catalogs.has(prev.catalogId) ? prev.catalogId : "all",
            importer:
              prev.importer === "all" || prev.importer === lossImporter(next)
                ? prev.importer
                : "all",
          };
        });
        setEditing(null);
        setPatchError(null);
      } else if (msg.type === "resolveResult") {
        if (msg.ok) {
          setEditing(null);
          setNotice(t("fixed"));
        } else {
          setPatchError(msg.error ?? t("applyFailed"));
        }
      }
    };
    window.addEventListener("message", onMessage);
    vscode.postMessage({ type: "ready" });
    return () => window.removeEventListener("message", onMessage);
  }, []);

  const entries = ir?.losses ?? [];
  const importer = ir ? lossImporter(ir) : undefined;
  const catalogs = useMemo(() => catalogOptions(ir?.losses ?? []), [ir]);
  const visible = ir ? filterLossEntries(entries, filters, importer) : [];
  const openCount = entries.filter((entry) => entry.status === "open").length;
  const outCount = entries.filter((entry) => entry.status === "outOfScope").length;

  const jump = (entry: IrLossEntry) => {
    const node = entry.nodeIds?.map((id) => findNodeAnywhere(ir as ProjectIR, id)).find(Boolean);
    if (node) {
      vscode.postMessage({ type: "jump", id: node.id });
    }
  };

  const beginResolve = (entry: IrLossEntry) => {
    const patch = ir ? defaultLossPatch(ir, entry) : undefined;
    if (!patch) {
      setNotice(t("noGuidedFix"));
      return;
    }
    const form = lossFormDef(patch.kind, locale);
    setEditing(entry.occurrenceId);
    setBasePatch(patch);
    setValues(lossFormValues(patch));
    setMode(form ? "form" : "json");
    setPatchText(lossPatchJson(patch));
    setPatchError(null);
    setNotice(null);
  };

  const applyResolve = (entry: IrLossEntry) => {
    if (mode === "form") {
      if (!basePatch) {
        setPatchError(t("chooseFix"));
        return;
      }
      const built = buildLossPatch(basePatch, values);
      if (!built.ok) {
        setPatchError(built.error);
        return;
      }
      vscode.postMessage({
        type: "resolve",
        occurrenceId: entry.occurrenceId,
        patch: built.patch,
      });
      return;
    }
    let patch: unknown;
    try {
      patch = JSON.parse(patchText);
    } catch (err) {
      setPatchError(err instanceof Error ? err.message : String(err));
      return;
    }
    if (!patch || typeof patch !== "object") {
      setPatchError(t("patchObject"));
      return;
    }
    vscode.postMessage({
      type: "resolve",
      occurrenceId: entry.occurrenceId,
      patch: patch as LossPatch,
    });
  };

  const switchMode = (next: "form" | "json") => {
    if (next === mode) {
      return;
    }
    if (next === "json") {
      // Keep the JSON editor in sync with the current guided values when they
      // are valid; otherwise leave the last patch text untouched.
      if (basePatch && mode === "form") {
        const built = buildLossPatch(basePatch, values);
        if (built.ok) {
          setPatchText(lossPatchJson(built.patch));
          setPatchError(null);
        }
      }
    } else if (basePatch) {
      try {
        const parsed = JSON.parse(patchText) as LossPatch;
        if (parsed && parsed.kind === basePatch.kind) {
          setBasePatch(parsed);
          setValues(lossFormValues(parsed));
          setPatchError(null);
        }
      } catch {
        // Keep the last valid guided values; the JSON error is not a form error.
      }
    }
    setMode(next);
  };

  if (!ir) {
    return <div className="rs-losses rs-losses-empty">{t("emptyOpen")}</div>;
  }

  return (
    <div className="rs-losses">
      <header className="rs-losses-header">
        <div className="rs-losses-title">{ir.meta.name}</div>
        <div className="rs-losses-meta" aria-live="polite" aria-atomic="true">
          {importer ? <span>{importer}</span> : <span>{t("handWritten")}</span>}
          <span>{t("needsAttention", { count: openCount })}</span>
          <span>{t("notPortable", { count: outCount })}</span>
        </div>
      </header>

      <div className="rs-losses-filters">
        <label>
          <span>{t("filterStatus")}</span>
          <select
            value={filters.status}
            onChange={(e) =>
              setFilters({ ...filters, status: e.target.value as LossFilters["status"] })
            }
          >
            <option value="all">{t("all")}</option>
            <option value="open">{t("statusOpen")}</option>
            <option value="outOfScope">{t("statusOut")}</option>
          </select>
        </label>
        <label>
          <span>{t("filterKind")}</span>
          <select
            value={filters.catalogId}
            onChange={(e) => setFilters({ ...filters, catalogId: e.target.value })}
          >
            <option value="all">{t("all")}</option>
            {catalogs.map((catalog) => (
              <option key={catalog} value={catalog}>
                {lossCatalogCopy(catalog, locale).title}
              </option>
            ))}
          </select>
        </label>
        <label>
          <span>{t("filterImporter")}</span>
          <select
            value={filters.importer}
            onChange={(e) => setFilters({ ...filters, importer: e.target.value })}
          >
            <option value="all">{t("all")}</option>
            {importer ? <option value={importer}>{importer}</option> : null}
          </select>
        </label>
      </div>

      {notice ? (
        <div className="rs-losses-notice" role="status" aria-live="polite">
          {notice}
        </div>
      ) : null}

      {entries.length === 0 ? (
        <div className="rs-losses-empty">{t("emptyLedger")}</div>
      ) : visible.length === 0 ? (
        <div className="rs-losses-empty">{t("emptyFilter")}</div>
      ) : (
        <ul className="rs-losses-list">
          {visible.map((entry) => {
            const copy = lossCatalogCopy(entry.catalogId, locale);
            const hinted = entry.nodeIds
              ?.map((id) => findNodeAnywhere(ir, id))
              .find(Boolean);
            const patch = defaultLossPatch(ir, entry);
            const resolvable = !!patch;
            const form = patch ? lossFormDef(patch.kind, locale) : undefined;
            return (
              <li key={entry.occurrenceId} className="rs-loss">
                <div className="rs-loss-head">
                  <span
                    className={`rs-loss-status rs-loss-${entry.status}`}
                    title={lossStatusHelp(entry.status, locale)}
                  >
                    {lossStatusLabel(entry.status, locale)}
                  </span>
                  <span className="rs-loss-catalog">{copy.title}</span>
                </div>
                <div className="rs-loss-provenance">
                  {lossProvenance(entry, importer, locale)}
                </div>
                <div className="rs-loss-explanation">{copy.explanation}</div>
                {entry.status === "outOfScope" ? (
                  <div className="rs-loss-reason">
                    {lossOutOfScopeReason(lossOutOfScopeReasonSource(entry), locale)}
                  </div>
                ) : null}
                <details className="rs-loss-payload">
                  <summary>{t("technicalDetails")}</summary>
                  <div className="rs-loss-detail-row">
                    {t("kindLabel")}: {entry.catalogId}
                  </div>
                  <div className="rs-loss-detail-row">
                    {t("sourceLabel")}: {entry.sourceRef}
                  </div>
                  {entry.message ? (
                    <div className="rs-loss-detail-row">
                      {t("readerNote")}: {entry.message}
                    </div>
                  ) : null}
                  {entry.payload !== undefined ? <pre>{entry.payload}</pre> : null}
                </details>
                <div className="rs-loss-actions">
                  <button
                    type="button"
                    disabled={!hinted}
                    title={
                      hinted
                        ? t("selectBlockTitle", { id: hinted.id })
                        : t("danglingHint")
                    }
                    onClick={() => jump(entry)}
                  >
                    {t("goToBlock")}
                  </button>
                  <button
                    type="button"
                    disabled={!resolvable}
                    title={
                      resolvable
                        ? t("fixThisTitle", {
                            kind: patchKindForCatalog(entry.catalogId) ?? "loss",
                          })
                        : t("noFixTitle")
                    }
                    onClick={() => beginResolve(entry)}
                  >
                    {t("fix")}
                  </button>
                </div>
                {editing === entry.occurrenceId && basePatch ? (
                  <div className="rs-loss-editor">
                    <div className="rs-loss-editor-head">
                      <span className="rs-loss-editor-title">
                        {form ? form.title : t("editJsonTitle")}
                      </span>
                      <span className="rs-loss-editor-target">
                        {lossPatchTarget(ir, basePatch)}
                      </span>
                    </div>
                    {form ? <div className="rs-loss-editor-intro">{form.intro}</div> : null}
                    <div className="rs-loss-mode">
                      {form ? (
                        <button
                          type="button"
                          className={mode === "form" ? "active" : ""}
                          onClick={() => switchMode("form")}
                        >
                          {t("guidedForm")}
                        </button>
                      ) : null}
                      <button
                        type="button"
                        className={mode === "json" ? "active" : ""}
                        onClick={() => switchMode("json")}
                      >
                        {t("editAsJson")}
                      </button>
                    </div>
                    {mode === "form" && form ? (
                      <div className="rs-loss-form">
                        {form.fields.map((field) => (
                          <label className="rs-loss-form-field" key={field.key}>
                            <span className="rs-loss-form-label">
                              {field.label}
                              {field.help ? (
                                <span className="rs-loss-help" title={field.help} role="img">
                                  ?
                                </span>
                              ) : null}
                            </span>
                            {field.type === "select" ? (
                              <select
                                value={String(values[field.key] ?? "")}
                                onChange={(e) =>
                                  setValues((prev) => ({ ...prev, [field.key]: e.target.value }))
                                }
                              >
                                {(field.options ?? []).map((option) => (
                                  <option key={option.value} value={option.value}>
                                    {option.label}
                                  </option>
                                ))}
                              </select>
                            ) : field.type === "checkbox" ? (
                              <input
                                type="checkbox"
                                checked={values[field.key] === true}
                                onChange={(e) =>
                                  setValues((prev) => ({ ...prev, [field.key]: e.target.checked }))
                                }
                              />
                            ) : (
                              <input
                                type="text"
                                value={String(values[field.key] ?? "")}
                                placeholder={field.placeholder}
                                onChange={(e) =>
                                  setValues((prev) => ({ ...prev, [field.key]: e.target.value }))
                                }
                              />
                            )}
                          </label>
                        ))}
                      </div>
                    ) : (
                      <textarea
                        value={patchText}
                        spellCheck={false}
                        onChange={(e) => setPatchText(e.target.value)}
                      />
                    )}
                    {patchError ? (
                      <div className="rs-loss-error" role="alert">
                        {patchError}
                      </div>
                    ) : null}
                    <div className="rs-loss-actions">
                      <button type="button" onClick={() => applyResolve(entry)}>
                        {mode === "form" ? t("applyFix") : t("applyJson")}
                      </button>
                      <button type="button" onClick={() => setEditing(null)}>
                        {t("cancel")}
                      </button>
                    </div>
                  </div>
                ) : null}
              </li>
            );
          })}
        </ul>
      )}

      {(ir.decisions ?? []).length > 0 ? (
        <section className="rs-losses-decisions">
          <h2>{t("decisions")}</h2>
          <ul>
            {(ir.decisions ?? []).map((decision: IrLossDecision) => {
              const state = decisionState(ir, decision);
              return (
                <li key={decision.occurrenceId}>
                  <div className="rs-loss-head">
                    <span className={`rs-loss-status rs-decision-${state}`}>
                      {decisionStateLabel(state, locale)}
                    </span>
                    <span className="rs-loss-catalog">
                      {lossCatalogCopy(decision.catalogId, locale).title}
                    </span>
                  </div>
                  <div className="rs-loss-provenance">{decision.sourceRef}</div>
                  <details className="rs-loss-payload">
                    <summary>{t("patch")}</summary>
                    <pre>{canonicalJson(decision.patch)}</pre>
                  </details>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}
    </div>
  );
}

const rootEl = document.getElementById("root");
if (rootEl) {
  createRoot(rootEl).render(<App />);
}
