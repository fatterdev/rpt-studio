// User-facing notification copy (D017 / WP30, i18n D017 / WP31). Notifications
// speak in plain product language: workspace-relative paths, action buttons
// instead of command ids, and no internal form jargon ("working", "container",
// "sealed"). Pure and vscode-free so the copy gate (scripts/test-userCopy.mjs)
// can pin it in both languages.
import * as path from "node:path";
import { Catalog, Locale, resolveLocale, translator } from "./i18n";

export type ReportsetForm = "file" | "legacy" | "container" | "sealed";

const COPY = {
  formFile: {
    en: "single-file reportset (.rpts)",
    it: "reportset a file singolo (.rpts)",
  },
  formLegacy: {
    en: "single-file reportset (.rpts)",
    it: "reportset a file singolo (.rpts)",
  },
  formContainer: {
    en: "folder reportset (.rpts folder)",
    it: "reportset in cartella (.rpts)",
  },
  formSealed: {
    en: "packed reportset (.rptz)",
    it: "reportset compattato (.rptz)",
  },
  shortFile: { en: "file", it: "file" },
  shortLegacy: { en: "legacy file", it: "file legacy" },
  shortContainer: { en: "folder", it: "cartella" },
  shortSealed: { en: "packed", it: "compattato" },
  ambiguity: {
    en: 'rpt-studio: "{id}" exists twice — {a} and {b}. Keep one of them.',
    it: 'rpt-studio: "{id}" esiste due volte — {a} e {b}. Conservane uno.',
  },
  migrated: {
    en: "rpt-studio: this report uses an older format. It was upgraded in memory; save to write the new format.",
    it: "rpt-studio: questo report usa un formato precedente. È stato aggiornato in memoria; salva per scrivere il nuovo formato.",
  },
  alreadyForm: {
    en: 'rpt-studio: "{id}" is already a {form}.',
    it: 'rpt-studio: "{id}" è già: {form}.',
  },
  convertDone: {
    en: 'rpt-studio: "{id}" is now a {form} at {path}.',
    it: 'rpt-studio: "{id}" ora è: {form} in {path}.',
  },
  removeSource: {
    en: "Remove the {form} at {path} now that {target} is written?",
    it: "Rimuovere {form} in {path} ora che {target} è stato scritto?",
  },
  unpackReplace: {
    en: 'Replace {path} and remove the packed "{id}.rptz"?',
    it: 'Sostituire {path} e rimuovere il file compattato "{id}.rptz"?',
  },
  unpack: {
    en: 'Unpack "{id}.rptz" to {path} and remove the packed file?',
    it: 'Estrarre "{id}.rptz" in {path} e rimuovere il file compattato?',
  },
  promote: {
    en: 'Sample data lives beside the report file. Move "{id}.rpts" into its own folder so it can hold sample-data.json and images?',
    it: 'I dati di esempio vivono accanto al file del report. Spostare "{id}.rpts" in una cartella dedicata per ospitare sample-data.json e le immagini?',
  },
  promoteAssets: {
    en: 'Move "{id}.rpts" into its own folder so images can live in an assets/ folder beside it?',
    it: 'Spostare "{id}.rpts" in una cartella dedicata così le immagini possono vivere in una cartella assets/ accanto al file?',
  },
  sealedSample: {
    en: 'Sample data is stored inside the packed "{id}.rptz". Unpack the reportset to edit it.',
    it: 'I dati di esempio sono dentro il file compattato "{id}.rptz". Estrai il reportset per modificarli.',
  },
  promoteModel: {
    en: 'The data model lives inside the report manifest. Move "{id}.rpts" into its own folder so the model can be edited as data-model.json?',
    it: 'Il modello dati vive nel manifest del report. Spostare "{id}.rpts" in una cartella dedicata per modificare il modello come data-model.json?',
  },
  sealedModel: {
    en: 'The data model is stored inside the packed "{id}.rptz". Unpack the reportset to edit it.',
    it: 'Il modello dati è dentro il file compattato "{id}.rptz". Estrai il reportset per modificarlo.',
  },
  noReportset: {
    en: "rpt-studio: no reportset is open.",
    it: "rpt-studio: nessun reportset è aperto.",
  },
  packageDone: {
    en: "rpt-studio: packed {path} ({bytes} bytes).",
    it: "rpt-studio: compattato {path} ({bytes} byte).",
  },
  ledgerWritten: {
    en: "rpt-studio: wrote {path}.",
    it: "rpt-studio: scritto {path}.",
  },
  normalizeFilesPromoted: {
    en: 'rpt-studio: moved {count} image(s) into assets/ and converted "{id}" to a folder reportset.',
    it: 'rpt-studio: spostate {count} immagine/i in assets/ e convertito "{id}" in un reportset in cartella.',
  },
  normalizeFiles: {
    en: "rpt-studio: moved {count} image(s) into assets/.",
    it: "rpt-studio: spostate {count} immagine/i in assets/.",
  },
  normalizeEmbedded: {
    en: "rpt-studio: {embedded}; {missing}; {unsupported}. External image files are left on disk.",
    it: "rpt-studio: {embedded}; {missing}; {unsupported}. I file immagine esterni restano su disco.",
  },
  embeddedCount: { en: "{count} image(s) embedded", it: "{count} immagine/i incorporate" },
  missing: { en: "missing: {list}", it: "mancanti: {list}" },
  unsupported: { en: "unsupported: {list}", it: "non supportate: {list}" },
  exportDone: {
    en: "rpt-studio: exported {count} file(s) to {path}.",
    it: "rpt-studio: esportati {count} file in {path}.",
  },
  pdfSaved: { en: "rpt-studio: saved {path}.", it: "rpt-studio: salvato {path}." },
  pdfError: {
    en: "rpt-studio: cannot save the PDF — {message}",
    it: "rpt-studio: impossibile salvare il PDF — {message}",
  },
  actionOpenFile: { en: "Open file", it: "Apri file" },
  actionOpenFolder: { en: "Open folder", it: "Apri cartella" },
  actionReveal: { en: "Reveal in Explorer", it: "Mostra in Esplora file" },
  actionOpenLedger: { en: "Open ledger", it: "Apri registro" },
  actionOpenImportReport: { en: "Open import report", it: "Apri report di importazione" },
} satisfies Catalog;

let locale: Locale = "en";

/** The host calls this once at activation with `vscode.env.language`. */
export function setUserCopyLocale(tag: string | undefined): void {
  locale = resolveLocale(tag);
}

function t(key: keyof typeof COPY, params?: Record<string, string | number>): string {
  return translator(COPY, locale)(key, params);
}

/** The long form used in notifications. */
export function formName(form: ReportsetForm): string {
  switch (form) {
    case "file":
      return t("formFile");
    case "legacy":
      return t("formLegacy");
    case "container":
      return t("formContainer");
    case "sealed":
      return t("formSealed");
  }
}

/** The compact form used in tree descriptions. */
export function formShort(form: ReportsetForm): string {
  switch (form) {
    case "file":
      return t("shortFile");
    case "legacy":
      return t("shortLegacy");
    case "container":
      return t("shortContainer");
    case "sealed":
      return t("shortSealed");
  }
}

/**
 * A workspace-relative path with forward slashes; the absolute path when the
 * file lives outside the open folder (or no folder is open).
 */
export function displayPath(fsPath: string, rootPath?: string): string {
  if (!rootPath) {
    return fsPath;
  }
  const relative = path.relative(rootPath, fsPath);
  if (!relative || relative.startsWith("..") || path.isAbsolute(relative)) {
    return fsPath;
  }
  return relative.split(path.sep).join("/");
}

export function ambiguityText(
  id: string,
  rptsPath: string,
  sealedPath: string,
  rootPath?: string
): string {
  return t("ambiguity", {
    id,
    a: displayPath(rptsPath, rootPath),
    b: displayPath(sealedPath, rootPath),
  });
}

export function migratedText(): string {
  return t("migrated");
}

export function alreadyFormText(id: string, form: ReportsetForm): string {
  return t("alreadyForm", { id, form: formName(form) });
}

export function convertDoneText(
  id: string,
  form: ReportsetForm,
  targetPath: string,
  rootPath?: string
): string {
  return t("convertDone", {
    id,
    form: formName(form),
    path: displayPath(targetPath, rootPath),
  });
}

export function removeSourcePrompt(
  id: string,
  form: ReportsetForm,
  sourcePath: string,
  targetName: string,
  rootPath?: string
): string {
  return t("removeSource", {
    form: formName(form),
    path: displayPath(sourcePath, rootPath),
    target: targetName,
  });
}

export function unpackPrompt(
  id: string,
  targetPath: string,
  replace: boolean,
  rootPath?: string
): string {
  const target = displayPath(targetPath, rootPath);
  return replace ? t("unpackReplace", { id, path: target }) : t("unpack", { id, path: target });
}

export function promotePrompt(id: string): string {
  return t("promote", { id });
}

export function promoteForAssetsPrompt(id: string): string {
  return t("promoteAssets", { id });
}

export function sealedSampleText(id: string): string {
  return t("sealedSample", { id });
}

export function promoteModelPrompt(id: string): string {
  return t("promoteModel", { id });
}

export function sealedModelText(id: string): string {
  return t("sealedModel", { id });
}

export function noReportsetText(): string {
  return t("noReportset");
}

export function packageDoneText(targetPath: string, bytes: number, rootPath?: string): string {
  return t("packageDone", { path: displayPath(targetPath, rootPath), bytes });
}

export function ledgerWrittenText(targetPath: string, rootPath?: string): string {
  return t("ledgerWritten", { path: displayPath(targetPath, rootPath) });
}

export function normalizeFilesText(id: string, count: number, promoted: boolean): string {
  return promoted
    ? t("normalizeFilesPromoted", { id, count })
    : t("normalizeFiles", { count });
}

export function normalizeEmbeddedText(
  count: number,
  missing: string[],
  unsupported: string[]
): string {
  return t("normalizeEmbedded", {
    embedded: t("embeddedCount", { count }),
    missing: t("missing", { list: missing.join(", ") }),
    unsupported: t("unsupported", { list: unsupported.join(", ") }),
  });
}

export function exportDoneText(
  count: number,
  targetPath: string,
  rootPath?: string
): string {
  return t("exportDone", { count, path: displayPath(targetPath, rootPath) });
}

export function pdfSavedText(targetPath: string, rootPath?: string): string {
  return t("pdfSaved", { path: displayPath(targetPath, rootPath) });
}

export function pdfErrorText(message: string): string {
  return t("pdfError", { message });
}

export function actionOpenFile(): string {
  return t("actionOpenFile");
}

export function actionOpenFolder(): string {
  return t("actionOpenFolder");
}

export function actionReveal(): string {
  return t("actionReveal");
}

export function actionOpenLedger(): string {
  return t("actionOpenLedger");
}

export function actionOpenImportReport(): string {
  return t("actionOpenImportReport");
}
