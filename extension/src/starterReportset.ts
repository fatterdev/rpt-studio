// Writes a freshly built starter reportset (D020 / WP35). Pure over the shared
// `ReportsetFs`: the wizard writes a file form when there is no sample data and
// a container form (`<id>.rpts/` + manifest + `sample-data.json`) when there is.
// The canonical writer validates the IR; a starter is never written invalid.
import { ProjectIR } from "./ir";
import { PathReportsetRef, normalizePath } from "./reportsetPaths";
import {
  ReportsetFs,
  SAMPLE_DATA_FILENAME,
  sampleDataText,
  writeFileAtomic,
  writeLossLedgerCore,
} from "./reportsetCore";
import { canonicalIrText } from "./coreWasm";

export interface StarterWriteResult {
  ref: PathReportsetRef;
  manifestPath: string;
}

function joinPath(root: string, relative: string): string {
  const base = normalizePath(root);
  if (base === "/") {
    return `/${relative}`;
  }
  if (/^[A-Za-z]:\/$/.test(base)) {
    return `${base}${relative}`;
  }
  return `${base}/${relative}`;
}

/**
 * Writes a starter: `<root>/<id>.rpts` (file form) or
 * `<root>/<id>.rpts/<id>.rpts` + `sample-data.json` (container form). The
 * loss ledger is written beside it like every other reportset write.
 */
export async function writeStarterReportsetCore(
  fs: ReportsetFs,
  rootPath: string,
  id: string,
  ir: ProjectIR,
  sampleData?: unknown
): Promise<StarterWriteResult> {
  const text = canonicalIrText(ir);
  if (sampleData === undefined) {
    const manifest = joinPath(rootPath, `${id}.rpts`);
    await writeFileAtomic(fs, manifest, Buffer.from(text, "utf8"));
    await writeLossLedgerCore(fs, normalizePath(rootPath), ir);
    return {
      ref: { id, form: "file", rootPath: normalizePath(rootPath), manifestPath: manifest },
      manifestPath: manifest,
    };
  }
  const folder = joinPath(rootPath, `${id}.rpts`);
  await fs.mkdir(folder);
  const manifest = joinPath(folder, `${id}.rpts`);
  await writeFileAtomic(fs, manifest, Buffer.from(text, "utf8"));
  await writeFileAtomic(
    fs,
    joinPath(folder, SAMPLE_DATA_FILENAME),
    Buffer.from(sampleDataText(sampleData), "utf8")
  );
  await writeLossLedgerCore(fs, folder, ir);
  return {
    ref: { id, form: "container", rootPath: folder, manifestPath: manifest },
    manifestPath: manifest,
  };
}
