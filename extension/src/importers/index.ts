export type {
  Importer,
  ImporterProbe,
  ImportResult,
} from "./types";

import type * as vscode from "vscode";
import { createBirtImporter } from "./birt";
import { createCrystalImporter } from "./crystal";
import { createFrxImporter } from "./frx";
import { createJrxmlImporter } from "./jrxml";
import { createMrtImporter } from "./mrt";
import { createRdlImporter } from "./rdl";
import { createRepxImporter } from "./repx";
import type { Importer } from "./types";

export function listImporters(extensionUri: vscode.Uri): Importer[] {
  return [
    createCrystalImporter(extensionUri),
    createRdlImporter(extensionUri),
    createJrxmlImporter(extensionUri),
    createBirtImporter(extensionUri),
    createFrxImporter(extensionUri),
    createMrtImporter(extensionUri),
    createRepxImporter(extensionUri),
  ];
}

export function getImporter(
  extensionUri: vscode.Uri,
  id: string
): Importer | undefined {
  return listImporters(extensionUri).find((importer) => importer.id === id);
}

const IMPORTER_EXTENSIONS: { id: string; label: string; extension: string }[] = [
  { id: "crystal", label: "Crystal Reports", extension: "rpt" },
  { id: "rdl", label: "SSRS Reports", extension: "rdl" },
  { id: "jrxml", label: "JasperReports", extension: "jrxml" },
  { id: "birt", label: "Eclipse BIRT", extension: "rptdesign" },
  { id: "frx", label: "FastReport", extension: "frx" },
  { id: "mrt", label: "Stimulsoft", extension: "mrt" },
  { id: "repx", label: "DevExpress", extension: "repx" },
];

export function importFileFilters(): { [name: string]: string[] } {
  const filters: { [name: string]: string[] } = {
    "All supported reports": IMPORTER_EXTENSIONS.map((d) => d.extension),
  };
  for (const descriptor of IMPORTER_EXTENSIONS) {
    filters[descriptor.label] = [descriptor.extension];
  }
  return filters;
}

export async function routeByExtension(
  importers: Importer[],
  sourceName: string
): Promise<Importer | undefined> {
  const extension = sourceName.toLowerCase().split(".").pop() ?? "";
  const id = IMPORTER_EXTENSIONS.find((d) => d.extension === extension)?.id;
  return id ? importers.find((importer) => importer.id === id) : undefined;
}

export async function routeByProbe(
  importers: Importer[],
  bytes: Uint8Array
): Promise<Importer | undefined> {
  for (const importer of importers) {
    try {
      if ((await importer.probe(bytes)).isReport) {
        return importer;
      }
    } catch {
      continue;
    }
  }
  return undefined;
}