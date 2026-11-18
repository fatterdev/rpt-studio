//! The sealed `.rptz` container codec (D016 / WP17).
//!
//! Implements the normative binary layout of `docs/formats/rptz.md`:
//!
//! ```text
//! "RPTZ" | containerVersion u16 | flags u8 | reserved u8 | entryCount u32
//! entry table (nameLen/name/codec/uncompressedLen/storedLen/sha256) × count
//! one raw DEFLATE stream per entry, in table order
//! sha256 trailer (32 bytes, when flags bit 0 is set)
//! ```
//!
//! The codec is **schema-agnostic**: it never parses the manifest. Entries go
//! in and come out byte-identical; the reportset rules of rptz §3 (fixed order,
//! closed name set, required `report.rpts`, referenced assets only) are
//! container rules, not IR knowledge. [`reportset_entries`] is the bridge that
//! turns the set produced by `v2::assets::collect_referenced_paths` into the
//! canonical entry list.
//!
//! Encoding and decoding both use the pure-Rust `miniz_oxide` codec (raw
//! DEFLATE, RFC 1951, level 9 — pinned for byte reproducibility, rptz §4/§5).
//! There is no C toolchain requirement on either path, and no raw fallback.
//! Every failure is loud and typed (rptz §7): nothing is guessed around.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{
    DecompressorOxide, decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
};
use sha2::{Digest, Sha256};

use crate::v2::assets::is_relative_path;

/// ASCII magic at offset 0: `52 50 54 5A`.
pub const MAGIC: [u8; 4] = *b"RPTZ";
/// The binary layout version implemented by this module (rptz §2).
pub const CONTAINER_VERSION: u16 = 1;
/// Codec value 1 = one raw DEFLATE stream (RFC 1951).
pub const CODEC_DEFLATE: u8 = 1;
/// Flag bit 0: the sha256 trailer is present.
pub const FLAG_SHA256_TRAILER: u8 = 0b0000_0001;
/// Maximum number of entries in one container (rptz §2/§6).
pub const MAX_ENTRIES: u32 = 4096;
/// Maximum entry-name length in bytes (rptz §2/§6).
pub const MAX_NAME_LEN: usize = 1024;
/// Expansion cap: the sum of `uncompressedLen` MUST be ≤ 256 MiB (rptz §6).
pub const MAX_TOTAL_UNCOMPRESSED: u64 = 256 * 1024 * 1024;
/// Length of a sha256 digest in bytes.
pub const SHA256_LEN: usize = 32;
/// The pinned DEFLATE encoder level (rptz §4).
pub const DEFLATE_LEVEL: u8 = 9;
/// The required manifest entry name (rptz §3).
pub const MANIFEST_ENTRY: &str = "report.rpts";
/// The optional preview-data entry name (rptz §3).
pub const SAMPLE_DATA_ENTRY: &str = "sample-data.json";
/// The asset entry prefix (rptz §3).
pub const ASSETS_PREFIX: &str = "assets/";

/// One reportset file: a container-relative name and its exact bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Entry {
    pub fn new(name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            bytes: bytes.into(),
        }
    }
}

/// A loud, typed container failure (rptz §7). Nothing is guessed around.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerError {
    /// The file does not start with the `RPTZ` magic.
    BadMagic,
    /// `containerVersion` is not the one this reader supports.
    UnsupportedContainerVersion { found: u16, supported: u16 },
    /// A reserved flag bit or the reserved header byte is set.
    ReservedBitsSet { flags: u8, reserved: u8 },
    /// `entryCount` is outside `1 ..= 4096`.
    EntryCountOutOfRange { found: u32 },
    /// A name is empty, too long, not UTF-8 or outside the §3 grammar.
    BadEntryName { name: String, reason: String },
    /// A grammar-valid name that is not part of the v1 closed set.
    UnknownEntry { name: String },
    /// The same name appears twice.
    DuplicateEntry { name: String },
    /// `report.rpts` is absent.
    MissingEntry { name: String },
    /// The fixed §3 order is violated.
    BadEntryOrder { name: String, reason: String },
    /// A codec value other than deflate (1).
    UnknownCodec { name: String, codec: u8 },
    /// The declared uncompressed size (per entry or summed) exceeds the cap.
    EntryTooLarge {
        name: String,
        declared: u64,
        cap: u64,
    },
    /// A stored length does not fit this platform's address space.
    PayloadTooLarge { name: String, stored: u64 },
    /// The entry table ends before all its records were read.
    TruncatedHeader { needed: u64, available: u64 },
    /// A payload extends past the file's payload section.
    TruncatedPayload {
        name: String,
        declared: u64,
        available: u64,
    },
    /// The sha256 trailer is shorter than 32 bytes.
    TruncatedTrailer { needed: u64, available: u64 },
    /// The decoded size differs from the declared `uncompressedLen`.
    LengthMismatch {
        name: String,
        declared: u64,
        actual: u64,
    },
    /// The DEFLATE stream expands past its declared `uncompressedLen`.
    ExpansionExceeded { name: String, declared: u64 },
    /// Per-entry or trailer sha256 mismatch.
    ChecksumMismatch { name: String },
    /// Bytes after the last payload (or a second DEFLATE stream inside one entry).
    TrailingBytes { extra: u64 },
    /// The payload is not one valid raw DEFLATE stream.
    Compression { name: String, message: String },
    /// Referenced asset files with no bytes beside the manifest.
    MissingFiles { paths: Vec<String> },
}

impl fmt::Display for ContainerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(
                f,
                "not a .rptz container: the file does not start with the RPTZ magic"
            ),
            Self::UnsupportedContainerVersion { found, supported } => write!(
                f,
                "unsupported .rptz containerVersion {found}; this reader supports {supported}"
            ),
            Self::ReservedBitsSet { flags, reserved } => write!(
                f,
                "reserved .rptz header bits are set (flags = 0x{flags:02X}, \
                 reserved = 0x{reserved:02X}); refusing to guess"
            ),
            Self::EntryCountOutOfRange { found } => {
                write!(f, "entryCount {found} is outside 1..={MAX_ENTRIES}")
            }
            Self::BadEntryName { name, reason } => {
                write!(f, "invalid .rptz entry name {name:?}: {reason}")
            }
            Self::UnknownEntry { name } => write!(
                f,
                "unknown .rptz entry {name:?}; v1 carries {MANIFEST_ENTRY}, \
                 {SAMPLE_DATA_ENTRY} and {ASSETS_PREFIX}* only"
            ),
            Self::DuplicateEntry { name } => write!(f, "duplicate .rptz entry {name:?}"),
            Self::MissingEntry { name } => {
                write!(f, "required .rptz entry {name:?} is missing")
            }
            Self::BadEntryOrder { name, reason } => write!(
                f,
                "entry {name:?} is out of the fixed .rptz order: {reason}"
            ),
            Self::UnknownCodec { name, codec } => write!(
                f,
                "entry {name:?} uses unknown codec {codec}; v1 supports deflate (1) only"
            ),
            Self::EntryTooLarge {
                name,
                declared,
                cap,
            } => write!(
                f,
                "entry {name:?} brings the declared uncompressed total to {declared} \
                 bytes; the expansion cap is {cap}"
            ),
            Self::PayloadTooLarge { name, stored } => write!(
                f,
                "entry {name:?} stores {stored} bytes, which does not fit this platform"
            ),
            Self::TruncatedHeader { needed, available } => write!(
                f,
                "truncated .rptz header/table: needed {needed} bytes, {available} available"
            ),
            Self::TruncatedPayload {
                name,
                declared,
                available,
            } => write!(
                f,
                "truncated payload for entry {name:?}: declared {declared} bytes, \
                 {available} available"
            ),
            Self::TruncatedTrailer { needed, available } => write!(
                f,
                "truncated .rptz sha256 trailer: needed {needed} bytes, {available} available"
            ),
            Self::LengthMismatch {
                name,
                declared,
                actual,
            } => write!(
                f,
                "entry {name:?} declares {declared} uncompressed bytes but decodes to {actual}"
            ),
            Self::ExpansionExceeded { name, declared } => write!(
                f,
                "entry {name:?} expands past its declared {declared} uncompressed bytes"
            ),
            Self::ChecksumMismatch { name } => write!(f, "sha256 mismatch for {name:?}"),
            Self::TrailingBytes { extra } => {
                write!(f, "{extra} unexpected trailing bytes in the .rptz payload")
            }
            Self::Compression { name, message } => write!(
                f,
                "entry {name:?} is not a valid single raw DEFLATE stream: {message}"
            ),
            Self::MissingFiles { paths } => write!(
                f,
                "the reportset references {} asset file(s) that are missing: {}",
                paths.len(),
                paths.join(", ")
            ),
        }
    }
}

impl std::error::Error for ContainerError {}

/// `true` when the bytes carry the `RPTZ` magic and a supported
/// `containerVersion` (the importer `probe` contract, rptz §7).
pub fn probe(bytes: &[u8]) -> bool {
    bytes.len() >= 6
        && &bytes[..4] == MAGIC
        && u16::from_le_bytes([bytes[4], bytes[5]]) == CONTAINER_VERSION
}

/// Encodes a reportset into a `.rptz` with the sha256 trailer enabled (the
/// writer default, rptz §2).
///
/// Entries are validated against the §3 closed name set and reordered into the
/// fixed order: `report.rpts` first, `sample-data.json` second, `assets/*`
/// bytewise. The manifest bytes are never parsed or rewritten.
pub fn encode(entries: &[Entry]) -> Result<Vec<u8>, ContainerError> {
    encode_with_trailer(entries, true)
}

/// [`encode`] with explicit control over the sha256 trailer flag. The flag
/// exists so minimal embedded writers may omit the trailer; readers accept
/// both forms (rptz §2).
pub fn encode_with_trailer(entries: &[Entry], trailer: bool) -> Result<Vec<u8>, ContainerError> {
    if entries.is_empty() || entries.len() > MAX_ENTRIES as usize {
        return Err(ContainerError::EntryCountOutOfRange {
            found: entries.len() as u32,
        });
    }

    let mut kinds = Vec::with_capacity(entries.len());
    let mut names = BTreeSet::new();
    for entry in entries {
        let kind = validate_name(&entry.name)?;
        if !names.insert(entry.name.clone()) {
            return Err(ContainerError::DuplicateEntry {
                name: entry.name.clone(),
            });
        }
        kinds.push(kind);
    }

    let ordered = canonical_order(entries, &kinds)?;

    let mut total_uncompressed = 0u64;
    for entry in &ordered {
        total_uncompressed = total_uncompressed
            .checked_add(entry.bytes.len() as u64)
            .ok_or_else(|| ContainerError::EntryTooLarge {
                name: entry.name.clone(),
                declared: u64::MAX,
                cap: MAX_TOTAL_UNCOMPRESSED,
            })?;
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
            return Err(ContainerError::EntryTooLarge {
                name: entry.name.clone(),
                declared: total_uncompressed,
                cap: MAX_TOTAL_UNCOMPRESSED,
            });
        }
    }

    let mut frames = Vec::with_capacity(ordered.len());
    for entry in &ordered {
        let frame = compress_to_vec(&entry.bytes, DEFLATE_LEVEL);
        frames.push(frame);
    }

    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&CONTAINER_VERSION.to_le_bytes());
    out.push(if trailer { FLAG_SHA256_TRAILER } else { 0 });
    out.push(0);
    out.extend_from_slice(&(ordered.len() as u32).to_le_bytes());

    for (entry, frame) in ordered.iter().zip(&frames) {
        out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        out.extend_from_slice(entry.name.as_bytes());
        out.push(CODEC_DEFLATE);
        out.extend_from_slice(&(entry.bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&(frame.len() as u64).to_le_bytes());
        out.extend_from_slice(&sha256(&entry.bytes));
    }
    for frame in &frames {
        out.extend_from_slice(frame);
    }
    if trailer {
        let digest = sha256(&out);
        out.extend_from_slice(&digest);
    }
    Ok(out)
}

/// Decodes and verifies a `.rptz`, returning entries in table (fixed) order.
///
/// The entry table is walked under every §6 guard before anything is
/// decompressed; each payload must be exactly one raw DEFLATE stream whose decoded
/// size and sha256 match the table, and the trailer (when present) must match
/// the file prefix.
pub fn decode(bytes: &[u8]) -> Result<Vec<Entry>, ContainerError> {
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return Err(ContainerError::BadMagic);
    }
    if bytes.len() < 12 {
        return Err(ContainerError::TruncatedHeader {
            needed: 12,
            available: bytes.len() as u64,
        });
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != CONTAINER_VERSION {
        return Err(ContainerError::UnsupportedContainerVersion {
            found: version,
            supported: CONTAINER_VERSION,
        });
    }
    let flags = bytes[6];
    let reserved = bytes[7];
    if flags & !FLAG_SHA256_TRAILER != 0 || reserved != 0 {
        return Err(ContainerError::ReservedBitsSet { flags, reserved });
    }
    let entry_count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if !(1..=MAX_ENTRIES).contains(&entry_count) {
        return Err(ContainerError::EntryCountOutOfRange { found: entry_count });
    }
    let has_trailer = flags & FLAG_SHA256_TRAILER != 0;
    let trailer_len = if has_trailer { SHA256_LEN } else { 0 };
    if bytes.len() < 12 + trailer_len {
        return Err(ContainerError::TruncatedTrailer {
            needed: trailer_len as u64,
            available: bytes.len().saturating_sub(12) as u64,
        });
    }
    let payload_end = bytes.len() - trailer_len;

    let mut reader = Reader::new(&bytes[..payload_end], 12);
    let mut records = Vec::with_capacity(entry_count as usize);
    let mut seen = BTreeSet::new();
    let mut total_uncompressed = 0u64;
    for _ in 0..entry_count {
        let name_len = reader.u16()? as usize;
        if name_len == 0 || name_len > MAX_NAME_LEN {
            return Err(ContainerError::BadEntryName {
                name: String::new(),
                reason: format!("nameLen {name_len} is outside 1..={MAX_NAME_LEN}"),
            });
        }
        let name_bytes = reader.take(name_len)?;
        let name = match std::str::from_utf8(name_bytes) {
            Ok(name) => name.to_string(),
            Err(_) => {
                return Err(ContainerError::BadEntryName {
                    name: String::from_utf8_lossy(name_bytes).into_owned(),
                    reason: "the name is not valid UTF-8".to_string(),
                });
            }
        };
        let kind = validate_name(&name)?;
        if !seen.insert(name.clone()) {
            return Err(ContainerError::DuplicateEntry { name });
        }
        let codec = reader.u8()?;
        if codec != CODEC_DEFLATE {
            return Err(ContainerError::UnknownCodec { name, codec });
        }
        let uncompressed_len = reader.u64()?;
        let stored_len = reader.u64()?;
        let mut digest = [0u8; SHA256_LEN];
        digest.copy_from_slice(reader.take(SHA256_LEN)?);

        total_uncompressed = total_uncompressed
            .checked_add(uncompressed_len)
            .ok_or_else(|| ContainerError::EntryTooLarge {
                name: name.clone(),
                declared: u64::MAX,
                cap: MAX_TOTAL_UNCOMPRESSED,
            })?;
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
            return Err(ContainerError::EntryTooLarge {
                name: name.clone(),
                declared: total_uncompressed,
                cap: MAX_TOTAL_UNCOMPRESSED,
            });
        }

        records.push(Record {
            name,
            kind,
            uncompressed_len,
            stored_len,
            sha256: digest,
            payload_offset: 0,
        });
    }

    // The fixed order is a §3 rule: check it before decompressing anything.
    validate_order(&records)?;

    let mut offset = reader.pos;
    for record in &mut records {
        let stored =
            usize::try_from(record.stored_len).map_err(|_| ContainerError::PayloadTooLarge {
                name: record.name.clone(),
                stored: record.stored_len,
            })?;
        let end = offset
            .checked_add(stored)
            .ok_or_else(|| ContainerError::PayloadTooLarge {
                name: record.name.clone(),
                stored: record.stored_len,
            })?;
        if end > payload_end {
            return Err(ContainerError::TruncatedPayload {
                name: record.name.clone(),
                declared: record.stored_len,
                available: (payload_end - offset) as u64,
            });
        }
        record.payload_offset = offset;
        offset = end;
    }
    if offset != payload_end {
        return Err(ContainerError::TrailingBytes {
            extra: (payload_end - offset) as u64,
        });
    }

    let mut entries = Vec::with_capacity(records.len());
    for record in records {
        let payload =
            &bytes[record.payload_offset..record.payload_offset + record.stored_len as usize];
        let data = decompress_entry(payload, record.uncompressed_len, &record.name)?;
        if sha256(&data) != record.sha256 {
            return Err(ContainerError::ChecksumMismatch { name: record.name });
        }
        entries.push(Entry {
            name: record.name,
            bytes: data,
        });
    }

    if has_trailer {
        let trailer = &bytes[payload_end..];
        if trailer != sha256(&bytes[..payload_end]).as_slice() {
            return Err(ContainerError::ChecksumMismatch {
                name: "trailer".to_string(),
            });
        }
    }

    Ok(entries)
}

/// Builds the canonical entry list from the reportset pieces (rptz §3/§8).
///
/// `referenced` is the set returned by
/// `rpt_core::v2::assets::collect_referenced_paths` (embedded `data:` URIs are
/// already excluded); `assets` maps those reportset-relative paths to their
/// bytes. Every referenced path must have bytes — a missing file fails with
/// the full list, never a silently incomplete container. Extra map entries are
/// not packed: only referenced assets belong to the template.
///
/// The returned entries are already in the fixed order and can be passed
/// directly to [`encode`].
pub fn reportset_entries(
    manifest: &[u8],
    sample_data: Option<&[u8]>,
    referenced: &BTreeSet<String>,
    assets: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<Entry>, ContainerError> {
    let missing: Vec<String> = referenced
        .iter()
        .filter(|path| !assets.contains_key(*path))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(ContainerError::MissingFiles { paths: missing });
    }
    for path in referenced {
        if !path.starts_with(ASSETS_PREFIX) {
            return Err(ContainerError::UnknownEntry { name: path.clone() });
        }
    }

    let mut entries = Vec::with_capacity(1 + usize::from(sample_data.is_some()) + referenced.len());
    entries.push(Entry::new(MANIFEST_ENTRY, manifest.to_vec()));
    if let Some(sample) = sample_data {
        entries.push(Entry::new(SAMPLE_DATA_ENTRY, sample.to_vec()));
    }
    for path in referenced {
        let bytes = assets
            .get(path)
            .expect("the missing-file check above guarantees the entry");
        entries.push(Entry::new(path.clone(), bytes.clone()));
    }
    for entry in &entries {
        validate_name(&entry.name)?;
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameKind {
    Manifest,
    SampleData,
    Asset,
}

#[derive(Debug)]
struct Record {
    name: String,
    kind: NameKind,
    uncompressed_len: u64,
    stored_len: u64,
    sha256: [u8; SHA256_LEN],
    payload_offset: usize,
}

fn validate_name(name: &str) -> Result<NameKind, ContainerError> {
    if name.is_empty() {
        return Err(ContainerError::BadEntryName {
            name: name.to_string(),
            reason: "the name is empty".to_string(),
        });
    }
    if name.len() > MAX_NAME_LEN {
        return Err(ContainerError::BadEntryName {
            name: name.to_string(),
            reason: format!(
                "the name is {} bytes; the cap is {MAX_NAME_LEN}",
                name.len()
            ),
        });
    }
    if !is_relative_path(name) {
        return Err(ContainerError::BadEntryName {
            name: name.to_string(),
            reason: "not a reportset-relative path (segments of \
                     [A-Za-z0-9][A-Za-z0-9 ._~-]*, no leading '/', no '..', \
                     no drive letters, no backslashes)"
                .to_string(),
        });
    }
    match name {
        MANIFEST_ENTRY => Ok(NameKind::Manifest),
        SAMPLE_DATA_ENTRY => Ok(NameKind::SampleData),
        _ if name.starts_with(ASSETS_PREFIX) => Ok(NameKind::Asset),
        _ => Err(ContainerError::UnknownEntry {
            name: name.to_string(),
        }),
    }
}

fn canonical_order<'a>(
    entries: &'a [Entry],
    kinds: &[NameKind],
) -> Result<Vec<&'a Entry>, ContainerError> {
    let mut manifest = None;
    let mut sample = None;
    let mut assets = Vec::new();
    for (entry, kind) in entries.iter().zip(kinds) {
        match kind {
            NameKind::Manifest => manifest = Some(entry),
            NameKind::SampleData => sample = Some(entry),
            NameKind::Asset => assets.push(entry),
        }
    }
    let manifest = manifest.ok_or_else(|| ContainerError::MissingEntry {
        name: MANIFEST_ENTRY.to_string(),
    })?;
    assets.sort_by(|left, right| left.name.as_bytes().cmp(right.name.as_bytes()));

    let mut ordered = Vec::with_capacity(entries.len());
    ordered.push(manifest);
    if let Some(sample) = sample {
        ordered.push(sample);
    }
    ordered.extend(assets);
    Ok(ordered)
}

fn validate_order(records: &[Record]) -> Result<(), ContainerError> {
    if !records
        .iter()
        .any(|record| record.kind == NameKind::Manifest)
    {
        return Err(ContainerError::MissingEntry {
            name: MANIFEST_ENTRY.to_string(),
        });
    }
    let mut last_asset: Option<&str> = None;
    for (index, record) in records.iter().enumerate() {
        match record.kind {
            NameKind::Manifest => {
                if index != 0 {
                    return Err(ContainerError::BadEntryOrder {
                        name: record.name.clone(),
                        reason: format!("{MANIFEST_ENTRY} must be entry 0"),
                    });
                }
            }
            NameKind::SampleData => {
                if index != 1 {
                    return Err(ContainerError::BadEntryOrder {
                        name: record.name.clone(),
                        reason: format!("{SAMPLE_DATA_ENTRY} must be entry 1 when present"),
                    });
                }
            }
            NameKind::Asset => {
                if let Some(previous) = last_asset {
                    if previous.as_bytes() >= record.name.as_bytes() {
                        return Err(ContainerError::BadEntryOrder {
                            name: record.name.clone(),
                            reason: format!(
                                "assets must be sorted bytewise by UTF-8 name; \
                                 {previous:?} precedes it"
                            ),
                        });
                    }
                }
                last_asset = Some(&record.name);
            }
        }
    }
    Ok(())
}

fn decompress_entry(payload: &[u8], declared: u64, name: &str) -> Result<Vec<u8>, ContainerError> {
    let declared_usize = usize::try_from(declared).map_err(|_| ContainerError::EntryTooLarge {
        name: name.to_string(),
        declared,
        cap: MAX_TOTAL_UNCOMPRESSED,
    })?;
    let mut data = vec![0u8; declared_usize];
    let mut decompressor = DecompressorOxide::new();
    let (status, in_consumed, out_consumed) = decompress(
        &mut decompressor,
        payload,
        &mut data,
        0,
        TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
    );
    match status {
        TINFLStatus::Done => {}
        // The declared buffer filled before the stream ended: the actual
        // expansion is larger than the table claims.
        TINFLStatus::HasMoreOutput => {
            return Err(ContainerError::ExpansionExceeded {
                name: name.to_string(),
                declared,
            });
        }
        other => {
            return Err(ContainerError::Compression {
                name: name.to_string(),
                message: status_message(other).to_string(),
            });
        }
    }

    let actual = out_consumed as u64;
    if actual != declared {
        return Err(ContainerError::LengthMismatch {
            name: name.to_string(),
            declared,
            actual,
        });
    }

    // One entry = exactly one raw DEFLATE stream. `decompress` stops at the
    // final block; leftover bytes are a concatenated stream or garbage.
    let stored = payload.len();
    if in_consumed != stored {
        return Err(ContainerError::TrailingBytes {
            extra: (stored - in_consumed) as u64,
        });
    }

    Ok(data)
}

fn status_message(status: TINFLStatus) -> &'static str {
    match status {
        TINFLStatus::FailedCannotMakeProgress => "truncated or malformed DEFLATE stream",
        TINFLStatus::BadParam => "invalid DEFLATE parameters",
        TINFLStatus::Adler32Mismatch => "Adler-32 mismatch (a zlib wrapper is not allowed)",
        TINFLStatus::Failed => "invalid DEFLATE data",
        TINFLStatus::NeedsMoreInput => "truncated DEFLATE stream",
        TINFLStatus::HasMoreOutput => "output exceeds the declared size",
        TINFLStatus::Done => "done",
    }
}

fn sha256(bytes: &[u8]) -> [u8; SHA256_LEN] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; SHA256_LEN];
    out.copy_from_slice(&digest);
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], pos: usize) -> Self {
        Self { bytes, pos }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], ContainerError> {
        let available = (self.bytes.len() - self.pos) as u64;
        let end = self
            .pos
            .checked_add(len)
            .ok_or(ContainerError::TruncatedHeader {
                needed: len as u64,
                available,
            })?;
        if end > self.bytes.len() {
            return Err(ContainerError::TruncatedHeader {
                needed: len as u64,
                available,
            });
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, ContainerError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ContainerError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u64(&mut self) -> Result<u64, ContainerError> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }
}
