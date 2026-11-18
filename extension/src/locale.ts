// Host UI locale helpers (D017 / WP31, U5). `vscode.env.language` is the
// workbench display language ("it", "en", "de", …); the webviews receive it
// with their messages and resolve it to a supported bundle.
import * as vscode from "vscode";
import { resolveLocale } from "./i18n";

export function uiLocale(): string {
  return vscode.env.language || "en";
}

/** A tiny host-side pair for strings that live in HTML chrome (titles). */
export function uiText(en: string, it: string): string {
  return resolveLocale(uiLocale()) === "it" ? it : en;
}
