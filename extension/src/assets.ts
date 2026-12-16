// Image asset pipeline (D020 / WP33). Pure and `vscode`-free: magic-byte
// sniffing, content-addressed naming (`assets/<slug>-<hash8>.<ext>`), the size
// limit and the PDF-encodability split. The host commands and the reportset
// cores use these rules; the webviews never import this module (it uses Node
// crypto), they receive the already-computed `AssetChoice` list.
//
// D018: an unsupported or oversized file is a typed error (`asset.encoding`,
// `asset.tooLarge`), never a silently ignored pick.
import { createHash } from "node:crypto";
import { ProjectIR, walkNodes } from "./ir";

/** The image asset size limit (D020 / WP33): 20 MiB per file. */
export const MAX_ASSET_BYTES = 20 * 1024 * 1024;

/** The asset folder inside the reportset (v2 §5.6 recommends `assets/`). */
export const ASSET_DIR = "assets";

export type ImageFormat = "png" | "jpeg" | "gif" | "webp" | "bmp" | "svg";

export interface SniffedImage {
  format: ImageFormat;
  mime: string;
  /** Canonical file extension (no dot). */
  extension: string;
}

const FORMATS: Record<ImageFormat, { mime: string; extension: string }> = {
  png: { mime: "image/png", extension: "png" },
  jpeg: { mime: "image/jpeg", extension: "jpg" },
  gif: { mime: "image/gif", extension: "gif" },
  webp: { mime: "image/webp", extension: "webp" },
  bmp: { mime: "image/bmp", extension: "bmp" },
  svg: { mime: "image/svg+xml", extension: "svg" },
};

/** A typed asset failure (D018): the code is stable, the message is human. */
export class AssetError extends Error {
  constructor(
    public readonly code: "asset.encoding" | "asset.tooLarge" | "asset.missing",
    message: string
  ) {
    super(message);
    this.name = "AssetError";
  }
}

function startsWith(bytes: Uint8Array, signature: number[], offset = 0): boolean {
  if (bytes.length < offset + signature.length) {
    return false;
  }
  return signature.every((value, index) => bytes[offset + index] === value);
}

function ascii(bytes: Uint8Array, offset: number, length: number): string {
  let out = "";
  for (let index = 0; index < length && offset + index < bytes.length; index++) {
    out += String.fromCharCode(bytes[offset + index]);
  }
  return out;
}

/**
 * Sniffs an image from its magic bytes. PNG, JPEG, GIF87a/89a, WebP, BMP and
 * SVG (text/XML). Returns `undefined` for anything else — the caller turns
 * that into an `asset.encoding` error.
 */
export function sniffImage(bytes: Uint8Array): SniffedImage | undefined {
  const result = (format: ImageFormat): SniffedImage => ({
    format,
    mime: FORMATS[format].mime,
    extension: FORMATS[format].extension,
  });
  if (startsWith(bytes, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) {
    return result("png");
  }
  if (startsWith(bytes, [0xff, 0xd8, 0xff])) {
    return result("jpeg");
  }
  if (ascii(bytes, 0, 6) === "GIF87a" || ascii(bytes, 0, 6) === "GIF89a") {
    return result("gif");
  }
  if (ascii(bytes, 0, 4) === "RIFF" && ascii(bytes, 8, 4) === "WEBP") {
    return result("webp");
  }
  if (ascii(bytes, 0, 2) === "BM") {
    return result("bmp");
  }
  // SVG is text: skip a UTF-8 BOM and leading whitespace, then look for the
  // root element (an XML declaration may precede it).
  let offset = 0;
  if (startsWith(bytes, [0xef, 0xbb, 0xbf])) {
    offset = 3;
  }
  while (
    offset < bytes.length &&
    (bytes[offset] === 0x20 ||
      bytes[offset] === 0x09 ||
      bytes[offset] === 0x0a ||
      bytes[offset] === 0x0d)
  ) {
    offset++;
  }
  const head = Buffer.from(bytes.subarray(offset, Math.min(bytes.length, offset + 4096)))
    .toString("utf8")
    .trimStart();
  if (head.startsWith("<svg") || (head.startsWith("<?xml") && head.includes("<svg"))) {
    return result("svg");
  }
  return undefined;
}

/** The sha256 hex digest of raw bytes. */
export function sha256Hex(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

/** A safe, lowercase slug from the original file name (`logo-final`). */
export function slugifyAssetName(name: string): string {
  const stem = name
    .replace(/^.*[\\/]/, "")
    .replace(/\.[^.]+$/, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40)
    .replace(/-+$/g, "");
  return stem || "image";
}

/** `assets/<slug>-<hash8>.<ext>` (POSIX relative path, D020 / WP33). */
export function assetFileName(originalName: string, bytes: Uint8Array): string {
  const sniffed = sniffImage(bytes);
  if (!sniffed) {
    throw new AssetError(
      "asset.encoding",
      `${originalName} is not a supported image (PNG, JPEG, GIF, WebP, BMP, SVG)`
    );
  }
  const hash = sha256Hex(bytes).slice(0, 8);
  return `${ASSET_DIR}/${slugifyAssetName(originalName)}-${hash}.${sniffed.extension}`;
}

/** Enforces the size limit and returns the sniffed format. */
export function validateAsset(
  name: string,
  bytes: Uint8Array
): SniffedImage {
  if (bytes.length > MAX_ASSET_BYTES) {
    throw new AssetError(
      "asset.tooLarge",
      `${name} is ${formatBytes(bytes.length)}; the limit is ${formatBytes(MAX_ASSET_BYTES)}`
    );
  }
  const sniffed = sniffImage(bytes);
  if (!sniffed) {
    throw new AssetError(
      "asset.encoding",
      `${name} is not a supported image (PNG, JPEG, GIF, WebP, BMP, SVG)`
    );
  }
  return sniffed;
}

/** `true` when the PDF writer can embed the format (RUNTIME.md §PDF). */
export function isPdfSafeFormat(format: ImageFormat): boolean {
  return format === "png" || format === "jpeg" || format === "bmp";
}

/** A short human size (`512 B`, `4.2 KB`, `3.1 MB`). */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${kb.toFixed(kb < 10 ? 1 : 0)} KB`;
  }
  const mb = kb / 1024;
  return `${mb.toFixed(mb < 10 ? 1 : 0)} MB`;
}

/** The display name of an asset path (`assets/logo-1a2b3c4d.png` → `logo-1a2b3c4d.png`). */
export function assetDisplayName(path: string): string {
  const index = path.lastIndexOf("/");
  return index >= 0 ? path.slice(index + 1) : path;
}

/** One picker entry: path, size, format and (for small files) a thumbnail. */
export interface AssetChoice {
  path: string;
  name: string;
  bytes: number;
  format: ImageFormat;
  pdfSafe: boolean;
  /** A `data:` URI for a small preview; absent when the payload is large. */
  thumbnail?: string;
}

/** The thumbnail cap: larger payloads are listed without a preview. */
export const ASSET_THUMBNAIL_LIMIT = 256 * 1024;

/** The picker list for a reportset asset map (path → base64). */
export function assetChoices(
  assets: Record<string, string>,
  thumbnailLimit = ASSET_THUMBNAIL_LIMIT
): AssetChoice[] {
  const choices: AssetChoice[] = [];
  for (const path of Object.keys(assets).sort()) {
    const bytes = Buffer.from(assets[path] ?? "", "base64");
    const sniffed = sniffImage(bytes);
    if (!sniffed) {
      continue; // a non-image companion is not an image choice
    }
    choices.push({
      path,
      name: assetDisplayName(path),
      bytes: bytes.length,
      format: sniffed.format,
      pdfSafe: isPdfSafeFormat(sniffed.format),
      thumbnail:
        bytes.length <= thumbnailLimit
          ? `data:${sniffed.mime};base64,${assets[path]}`
          : undefined,
    });
  }
  return choices;
}

/** The image nodes that reference `source` (for delete prompts and Problems). */
export function imageNodeIdsForSource(ir: ProjectIR, source: string): string[] {
  const ids: string[] = [];
  walkNodes(ir, (node) => {
    if (node.kind === "image" && node.image?.source === source) {
      ids.push(node.id);
    }
  });
  return ids;
}

/** Referenced image paths that the asset map does not carry. */
export function missingAssetPaths(
  ir: ProjectIR,
  assets: Record<string, string>
): string[] {
  const missing: string[] = [];
  walkNodes(ir, (node) => {
    const source = node.image?.source;
    if (
      node.kind === "image" &&
      source &&
      !source.startsWith("data:") &&
      !Object.prototype.hasOwnProperty.call(assets, source)
    ) {
      missing.push(source);
    }
  });
  return [...new Set(missing)].sort();
}

/** The dedupe key: the sha256 of an existing asset's decoded bytes. */
export function assetHash(base64: string): string {
  return sha256Hex(Buffer.from(base64, "base64"));
}
