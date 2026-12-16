// Host UI locale helpers (D017 / WP31, U5). `vscode.env.language` is the
// workbench display language ("it", "en", "de", …); the webviews receive it
// with their messages and resolve it to a supported bundle.
import * as vscode from "vscode";
import { resolveLocale } from "./i18n";

// D020 / WP36: the nearest project config's `[ui] locale` overrides the
// workbench display language for the host surface (D020 precedence).
let projectLocale: string | undefined;

export function setProjectLocale(value: string | undefined): void {
  projectLocale = value;
}

export function uiLocale(): string {
  return projectLocale || vscode.env.language || "en";
}

/** A tiny host-side pair for strings that live in HTML chrome (titles). */
export function uiText(en: string, it: string): string {
  return resolveLocale(uiLocale()) === "it" ? it : en;
}
