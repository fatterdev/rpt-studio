# rptz — the sealed report container (file collection + DEFLATE)

`.rptz` is rpt-studio's sealed form of a report: **one file containing the whole
reportset** — the v2 manifest plus its external assets and preview data, as a
collection of file entries. Extension of the project format defined by
[`rpts-v2.md`](rpts-v2.md) / [`ir-schema-v2.json`](ir-schema-v2.json).
Decision record: **D016**.

## 1. Identity and positioning

| Property | Value |
|---|---|
| Extension | **`.rptz`** |
| File name | `<report>.rptz` — the stem is the report id (`orders.rptz` ⇄ `orders.rpts` / `orders.rpts/`) |
| Distribution name | `template.rptz` (analogous to `template.rpts`) |
| Media type | `application/octet-stream` (no IANA registration) |
| Content | A header + an entry table + one raw DEFLATE stream per entry |
| Versioning | `containerVersion` (binary layout) + the manifest's own IR `schemaVersion` |

`.rptz` is **not** a third format to learn: the logical content is exactly the
reportset's files — the v2 manifest (byte-identical to the `.rpts` file) plus
the referenced `assets/` files and `sample-data.json` when present. The
container adds what a folder cannot: **one sealed file** for distribution and
storage, with per-entry integrity and compression.

Two roles, one file (D016):

- **Sealed distribution artifact** — the "compiled/sealed template" the
  runtime roadmap kept open: `rpt-studio.packageReport` emits it;
  `@rpt-studio/runtime` renders straight from the bytes (`loadBytes`).
- **First-class workspace form** — a reportset may be a folder (`orders.rpts/`
  with companions) or a sealed file (`orders.rptz`); the extension, the
  Reportsets tree and the MCP server treat both as the same report (§9). The
  `.rpts` JSON stays the human-diffable source of truth for git-reviewed
  repos; a report declares **one** canonical form, never both.

## 2. Binary layout (normative)

All integers little-endian.

```text
offset 0    "RPTZ"                 4 bytes, ASCII 52 50 54 5A — magic for probe()
offset 4    containerVersion       u16, = 1 for this spec
offset 6    flags                  u8 — bit 0: sha256 trailer present
                                        bits 1..7: reserved, MUST be 0 (writers);
                                        readers reject unknown bits set
offset 7    reserved               u8, MUST be 0
offset 8    entryCount             u32, 1 ..= 4096
offset 12   entry table            entryCount records, in order (below)
            payloads               entryCount raw DEFLATE streams, in table order
trailer     (when flag bit 0)      32 bytes: sha256 of every byte from offset 0
                                   through the end of the last payload
```

Entry table record:

```text
nameLen             u16, 1 ..= 1024
name                nameLen bytes, UTF-8, a reportset-relative path (§3)
codec               u8, = 1 (raw DEFLATE); other values are a loud read error in v1
uncompressedLen     u64, the decoded entry size
storedLen           u64, the payload size in this file
sha256              32 bytes: hash of the UNCOMPRESSED entry bytes
```

Readers:

1. Check the magic; check `containerVersion` ≤ the highest supported —
   **refuse newer loudly, never guess** (the FORMAT.md refusal rule, applied
   to the binary layout).
2. Reject any set reserved/unknown flag bit (forward features bump
   `containerVersion`; they never hide in flags).
3. Walk the entry table under the §6 guards (count, names, sizes, caps),
   **before decompressing anything**.
4. Decompress each entry under the expansion cap; verify its sha256 against
   the table — mismatch is a loud error, not a warning.
5. If the trailer flag is set, recompute sha256 over the file prefix and
   compare — mismatch is a loud error.

Writers: fixed entry order (§3), one raw DEFLATE stream per entry (§4), trailer flag
**set by default** (integrity on by default; the flag exists so minimal
embedded writers may omit it, not so defaults get weaker).

## 3. Entries — the reportset, file by file

An `.rptz` contains exactly the reportset's canonical files:

| Name | Required | Content |
|---|---|---|
| `report.rpts` | **yes**, always entry 0 | The v2 manifest, **byte-identical** to the `.rpts` file it seals |
| `sample-data.json` | no, entry 1 when present | The reportset's preview data (v2 §2.1) |
| `assets/<path>` | as referenced | The external image assets referenced by the manifest |

Rules:

- **Name grammar** — entry names are valid `image.source` paths (the
  `ir-schema-v2.json` pattern): relative, segments of
  `[A-Za-z0-9][A-Za-z0-9 ._~-]*` joined by single `/`. No leading `/`, no
  `..`, no drive letters, no backslashes, no duplicates. A name that fails the
  grammar is a loud read error (anti-path-traversal is normative, §6).
- **Fixed order** (determinism): `report.rpts` first, then
  `sample-data.json` (when present), then the `assets/` entries sorted
  bytewise by UTF-8 name. No other names exist in v1 — unknown names are a
  loud read error (additive entry kinds bump `containerVersion`).
- **The manifest is never rewritten by the container.** Packing preserves its
  bytes exactly. Embedded `data:` URI image sources stay inside the manifest
  (they are document content, not attachments); converting them to external
  files is the explicit `normalizeToFiles` conversion at the IR layer
  (rpts-v2 §2.1), never a silent rewrite by the packer.
- **Referenced assets only**: packing includes every distinct path-referenced
  `image.source` of the manifest and nothing else. Unreferenced files in the
  reportset folder are not part of the template and are not packed.
  `loss-ledger.md` (a generated projection) is never packed.
- **Missing files are loud**: a referenced `image.source` with no file beside
  the manifest fails packing with the list of missing paths — never a
  silently incomplete container.

## 4. DEFLATE framing

- Each entry payload is **exactly one raw DEFLATE stream** (RFC 1951): no
  zlib or gzip wrapper, no dictionaries, no concatenated streams.
- Reference writer parameters: **compression level 9** (pinned for
  byte-reproducibility, §5). Readers accept **any valid raw DEFLATE stream**
  (any level, with stored or Huffman blocks).
- Both directions are pure Rust (`miniz_oxide`): the read and write paths have
  **no C toolchain requirement**, and the wasm build is a plain Rust target —
  no `zstd-sys`/clang gate. There is no raw fallback: the codec is the format.
  The pre-release history (zstd spike → DEFLATE) is recorded in §11 and the
  changelog.

## 5. Integrity and determinism

Two different properties, deliberately separated:

- **Integrity** (a property of the file): per-entry sha256 always, plus the
  sha256 trailer by default. Corruption is detected loudly and names the
  offending entry. It is independent of the encoder that produced the file.
- **Reproducibility** (a property of the toolchain): the same reportset packed
  twice by the same toolchain (same entry bytes, same `miniz_oxide` version,
  same parameters) yields **byte-identical** files. Across `miniz_oxide`
  versions this is explicitly **not** guaranteed. CI builds pin the toolchain
  when byte-comparison matters.

Deterministic inputs: the fixed entry order and name set (§3), the manifest
preserved byte-for-byte, and the frame parameters (§4). What remains variable
is the compressor's version — hence the hashes.

## 6. Limits and security (normative)

| Guard | Rule |
|---|---|
| Expansion cap | The sum of `uncompressedLen` **MUST be ≤ 256 MiB**; readers enforce the declared sizes before decompression and the actual expansion while decoding, failing loudly (decompression-bomb guard) |
| Entry count | 1 ..= 4096; names ≤ 1024 bytes; a record whose sizes exceed the caps is rejected before any allocation |
| Path traversal | Names failing the §3 grammar are rejected before any filesystem write; expansion never writes outside the destination folder |
| No execution | Entries are data only: no code, no includes, no network. The manifest's expression scripts are sandboxed by the IR engine (D014) |
| Known content | The v1 name set is closed (§3); unknown names and unknown codec values are loud read errors |
| Size honesty | `storedLen`/`uncompressedLen` must be consistent with the actual bytes and the caps; truncated or oversized files are loud errors |

## 7. Probing and error handling

`probe(bytes)` (the importer contract) = magic check: `52 50 54 5A` at
offset 0 and a supported `containerVersion`. All failures are loud and typed
— `BadMagic`, `UnsupportedContainerVersion { found, supported }`,
`ReservedBitsSet`, `ChecksumMismatch`, `EntryTooLarge`, `PayloadTooLarge`,
`BadEntryName`, `UnknownEntry`, `DuplicateEntry`, `MissingEntry`,
`BadEntryOrder`, `TruncatedHeader`, `TruncatedPayload`, `TruncatedTrailer`,
`LengthMismatch`, `ExpansionExceeded`, `TrailingBytes`, `Compression` —
never guessed-around. A `.rptz` whose manifest carries an
IR `schemaVersion` the reader does not support fails with the IR's own
refusal error after extraction (the two version axes fail independently and
both loudly).

## 8. Packing and unpacking

**Packing** (`.rpts` form → `.rptz`) is an app-layer operation over the pure
codec (`rpt-core::container` takes an explicit entry list; it never parses the
IR):

1. Resolve the reportset form (file `orders.rpts` or folder `orders.rpts/`).
2. Read the manifest bytes as-is.
3. Parse the manifest through the IR layer, collect the distinct
   path-referenced `image.source` values, read those files beside the
   manifest; add `sample-data.json` when present.
4. Hand `[{name, bytes}]` to the codec: fixed order, per-entry DEFLATE, hashes,
   trailer.
5. Write `orders.rptz` beside the reportset.

**Unpacking** (`.rptz` → `.rpts` form) is the inverse: verify everything,
write the entries to `orders.rpts/` (creating `assets/` as needed) — or, when
the entry set is exactly `report.rpts` (no companions), write the single file
`orders.rpts`. The form is reconstructed from the entry set; no shape metadata
exists. A referenced `image.source` with no matching entry is impossible by
construction in a valid container (packing fails instead, §3); a container
hand-edited to drop an entry unpacks the manifest and the remaining files, and
renders the missing image under the honest `missingAsset` rule.

## 9. Workspace integration

A **reportset** is a folder (`orders.rpts/`) or a sealed file (`orders.rptz`),
or a single self-contained file (`orders.rpts`) — three forms, one id
(rpts-v2 §2.1). The sealed form is the reportset, not an export of it.

| Rule | Detail |
|---|---|
| One canonical form | `orders.rpts` (file or folder) and `orders.rptz` in the same parent are the **same id in two forms** → a loud ambiguity error with an explicit resolution command. The product never writes both, never silently prefers one |
| Save | `rpt-studio.saveReport` writes the reportset's canonical form |
| Convert | Explicit commands both ways: `rpt-studio.convertToRptz` (pack; the folder/file is removed after confirmation) and `rpt-studio.convertToRpts` (unpack; the `.rptz` is removed after confirmation) |
| Normalize | `rpt-studio.normalizeToFiles` (embedded `data:` URIs → files under `assets/`, with the naming rule of rpts-v2 §5.6) and `rpt-studio.normalizeToEmbedded` (files → `data:` URIs; missing files are reported, never guessed). Both are explicit and reported |
| Detection | The working-set scanner treats `orders.rptz` exactly like `orders.rpts` / `orders.rpts/` — Reportsets tree, designer, MCP all open it |
| Git note (honest) | `.rptz` is binary: diffs are opaque and each save rewrites the file. Human-reviewed repos should keep `.rpts` (+ committed `assets/`); `.rptz` suits machine-first repos, archives and distribution. Git LFS-friendly |

**The AI boundary.** AI agents edit a sealed reportset through the MCP server:
`unpack` (bytes → reportset in memory) → semantic operations (the same tools
as `.rpts` reports) → `pack`. Direct LLM editing of the binary file is not a
design goal — the format is machine-first by intent; agents that need
prompt-visible text use `.rpts` or the `reports://{id}/definition` resource.
The MCP tools accept any form transparently: the caller never branches on
folder vs sealed.

## 10. Producer / consumer matrix

| Tool | Role |
|---|---|
| `rpt-core::container` (codec) | pack/unpack primitives: header, entry table, per-entry raw DEFLATE streams, hashes, trailer, all §6 guards. Encode and decode via `miniz_oxide` (pure Rust, wasm-safe — no C toolchain). Schema-agnostic: entries in, entries out |
| `rpt-runtime-wasm` | `pack`/`unpack`/`load_bytes` facades over the codec |
| `@rpt-studio/runtime` | `loadBytes(bytes)` → render directly from a `.rptz` (decode inside the WASM module; the JS side passes bytes only — no JS compression dependency) |
| `rpt-studio.packageReport` | Emits `template.rptz` beside / instead of the runtime bundle's `template.rpts` |
| `rpt-studio.convertToRptz` / `convertToRpts` | §9 conversions |
| Importers | `probe(bytes)` recognizes `.rptz` only to refuse-with-guidance (a `.rptz` is *our* format — expand it, don't re-import it) |
| MCP server | `package_report` tool; `reports://{id}/artifact` resource serves the bytes; the editing loop is unpack → ops → pack (§9) |
| Designer | opens/saves either canonical form (§9); the canvas is agnostic — it always edits the in-memory reportset |

## 11. Versioning and compatibility

- `containerVersion` versions the **binary layout** (header, flags, entry
  table, compression policy). This document is version **1**. A breaking
  layout change bumps it; readers refuse newer versions loudly.
- The manifest's IR `schemaVersion` is carried inside, untouched: the
  container holds exactly one manifest document, v2 today, and the IR refusal
  rules apply after extraction. The two axes evolve independently.
- Reserved flag bits and the `reserved` byte are the only in-layout forward
  escapes, and using them bumps `containerVersion` anyway — readers reject
  unknown bits on sight (§2).
- Additive changes inside the manifest are the IR's own additive policy, not
  the container's concern — the container never parses it.
- **Superseded before implementation**: the first draft of this document
  (2026-11-05) specified a single ZSTD frame over a CBOR payload that embedded
  the assets map. No implementation shipped against it. This revision — the
  file-collection container — replaces it entirely: no CBOR codec, no
  embedded-assets payload variant, one normative schema
  ([`ir-schema-v2.json`](ir-schema-v2.json)).
- **Pre-release codec revision (2026-11-09)**: WP17 first implemented this
  layout with ZSTD (zstd encoder, ruzstd decoder). The wasm bundle cost and
  the clang/zstd-sys build requirement were disproportionate for a
  file-collection container whose largest entries are already-compressed
  images. The codec is now **raw DEFLATE via `miniz_oxide`** (pure Rust,
  already in the workspace for PNG inflate). No `.rptz` artifact shipped
  outside the test suite, so `containerVersion` stays **1**: the binary layout
  is unchanged, and codec value 1 now means DEFLATE. No compatibility is owed
  to the withdrawn zstd implementation.

## 12. Examples

Header of a trailer-bearing file with a manifest and one asset (annotations):

```text
52 50 54 5A            "RPTZ"
01 00                  containerVersion = 1 (u16 LE)
01                     flags: sha256 trailer present
00                     reserved
02 00 00 00            entryCount = 2
11 00                  nameLen = 17
72 65 70 6F 72 74 2E 72 70 74 73      "report.rpts"
01                     codec = 1 (deflate)
A0 0F 00 00 00 00 00 00               uncompressedLen = 4000
6C 0C 00 00 00 00 00 00               storedLen = 3180
<32-byte sha256 of the 4000 manifest bytes>
12 00                  nameLen = 18
61 73 73 65 74 73 2F 6C 6F 67 6F 2E 70 6E 67   "assets/logo.png"
01                     codec = 1 (deflate)
…                      sizes, sha256, then the two deflate streams
… … … …                32-byte sha256 trailer over the file prefix
```

Lifecycle:

```text
orders.rpts/                       (container form: manifest + assets/)
  → rpt-studio.convertToRptz       → orders.rptz (single file, same reportset)
  → @rpt-studio/runtime loadBytes  → renderToHtml(data) in a browser
  → rpt-studio.convertToRpts       → orders.rpts/ (manifest + assets/ restored)
```

## Changelog

- **Pre-release codec revision (2026-11-09)** — the initial v1 layout was
  first implemented with ZSTD in WP17; the pre-release review replaced the
  codec with raw DEFLATE (`miniz_oxide`) to remove zstd-sys/clang and the
  wasm bundle cost. `containerVersion` stays 1; no `.rptz` artifact shipped
  against the zstd implementation. The rest of the layout is unchanged.
- **containerVersion 1 (this document)** — initial layout: `RPTZ` magic,
  u16 LE version, flags (bit 0 = sha256 trailer), `u32` entry count, entry
  table (name, codec, sizes, per-entry sha256), one raw DEFLATE stream per
  entry, fixed entry order, 256 MiB expansion cap, path-traversal grammar,
  refusal rules, workspace-form rules (D016). The pre-implementation CBOR
  draft is superseded (§11). Specification lands before implementation (repo
  rule).
