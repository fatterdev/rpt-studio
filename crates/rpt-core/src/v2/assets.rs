//! Image sources and the reportset asset layer (rpts-v2 §5.6).
//!
//! `image.source` is hybrid: a relative path from the manifest or a `data:`
//! URI. This module owns the grammar, the deterministic naming rule (sanitized
//! original name → `img-<12hex sha256>` fallback, content dedup, `-2`/`-3`
//! collisions) and the pure in-memory conversions `externalize`/`embed`.
//! Filesystem I/O stays with the host (the codec takes explicit entries).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::v2::{Node, ProjectIr};
use crate::{b64, sha256_hex};

/// A parsed `image.source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSource<'a> {
    /// A reportset-relative path (no leading `/`, no `..`, no backslashes).
    Path(&'a str),
    /// An embedded `data:image/...;base64,...` URI.
    DataUri {
        media_type: &'a str,
        payload: &'a str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSourceError {
    Empty,
    InvalidPath(String),
    InvalidDataUri(String),
    InvalidBase64,
}

impl fmt::Display for ImageSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "image.source is empty"),
            Self::InvalidPath(path) => write!(
                f,
                "image.source {path:?} is not a valid reportset-relative path \
                 (segments of [A-Za-z0-9][A-Za-z0-9 ._~-]*, no leading '/', no '..', \
                 no drive letters, no backslashes)"
            ),
            Self::InvalidDataUri(reason) => {
                write!(f, "image.source data URI is invalid: {reason}")
            }
            Self::InvalidBase64 => write!(f, "image.source data URI carries invalid base64"),
        }
    }
}

impl std::error::Error for ImageSourceError {}

/// Parses an `image.source` value (rpts-v2 invariant 15).
pub fn parse_image_source(source: &str) -> Result<ImageSource<'_>, ImageSourceError> {
    if source.is_empty() {
        return Err(ImageSourceError::Empty);
    }
    if let Some(rest) = source.strip_prefix("data:") {
        let (meta, payload) = rest
            .split_once(',')
            .ok_or_else(|| ImageSourceError::InvalidDataUri("missing ','".into()))?;
        let media_type = meta
            .strip_suffix(";base64")
            .ok_or_else(|| ImageSourceError::InvalidDataUri("missing ';base64'".into()))?;
        if !is_recognized_image_media_type(media_type) {
            return Err(ImageSourceError::InvalidDataUri(format!(
                "media type {media_type:?} is not a recognized image type"
            )));
        }
        if !is_strict_base64(payload) {
            return Err(ImageSourceError::InvalidBase64);
        }
        return Ok(ImageSource::DataUri {
            media_type,
            payload,
        });
    }
    if is_relative_path(source) {
        Ok(ImageSource::Path(source))
    } else {
        Err(ImageSourceError::InvalidPath(source.to_string()))
    }
}

/// `true` for a recognized embedded image media type.
pub fn is_recognized_image_media_type(media_type: &str) -> bool {
    matches!(
        media_type,
        "image/png"
            | "image/jpeg"
            | "image/jpg"
            | "image/gif"
            | "image/webp"
            | "image/bmp"
            | "image/svg+xml"
    )
}

/// The reportset-relative path grammar (rpts-v2 §5.6 / rptz §3): segments of
/// `[A-Za-z0-9][A-Za-z0-9 ._~-]*` joined by single `/`. Rejects empty
/// segments, `.`/`..`, leading `/`, drive letters and backslashes.
pub fn is_relative_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return false;
    }
    path.split('/').all(|segment| {
        let mut chars = segment.chars();
        match chars.next() {
            Some(first) if first.is_ascii_alphanumeric() => {}
            _ => return false,
        }
        segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '~' | '-'))
    })
}

fn is_strict_base64(payload: &str) -> bool {
    if payload.is_empty() {
        return false;
    }
    let bytes = payload.as_bytes();
    let padding = bytes.iter().rev().take_while(|b| **b == b'=').count();
    if padding > 2 {
        return false;
    }
    let body = &bytes[..bytes.len() - padding];
    if body
        .iter()
        .any(|b| !(b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/'))
    {
        return false;
    }
    // RFC 4648 padding is conventional; the schema also accepts the unpadded
    // form, so a body of 2/3 mod 4 is legal while a lone trailing char is not.
    if padding > 0 && payload.len() % 4 != 0 {
        return false;
    }
    if padding == 0 && payload.len() % 4 == 1 {
        return false;
    }
    b64::decode(payload).is_some_and(|decoded| !decoded.is_empty())
}

/// `true` when the source is embedded (a `data:` URI).
pub fn is_data_uri(source: &str) -> bool {
    source.starts_with("data:")
}

/// The conventional file extension for a media type.
pub fn extension_for_media_type(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        _ => "bin",
    }
}

/// The media type of image bytes by magic number. Bytes always decide the
/// decode; an extension is only a hint (rpts-v2 §5.6).
pub fn media_type_for_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(b"\xFF\xD8\xFF") {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    let head = &bytes[..bytes.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg")) {
        return Some("image/svg+xml");
    }
    None
}

/// The sanitized original file name, or the content-hash fallback
/// (`img-<12hex sha256>.<ext>`), prefixed with `assets/` (rpts-v2 §5.6).
pub fn sanitize_asset_file_name(
    original_name: Option<&str>,
    media_type: &str,
    bytes: &[u8],
) -> String {
    let extension = original_name
        .and_then(original_extension)
        .filter(|ext| is_recognized_extension(ext))
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_else(|| extension_for_media_type(media_type).to_string());
    let stem = original_name
        .and_then(sanitized_stem)
        .unwrap_or_else(|| format!("img-{}", &sha256_hex(bytes)[..12]));
    format!("assets/{stem}.{extension}")
}

fn original_extension(name: &str) -> Option<&str> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, extension) = base.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() {
        return None;
    }
    Some(extension)
}

fn is_recognized_extension(extension: &str) -> bool {
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg"
    )
}

fn sanitized_stem(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let base = match base.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => base,
    };
    let mut out = String::new();
    let mut last_dash = false;
    for ch in base.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' || lower == '~' {
            out.push(lower);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Appends `-2`, `-3`, … before the extension until the path is unique
/// case-insensitively (`used` stores lowercased names).
pub fn unique_asset_path(candidate: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(candidate.to_ascii_lowercase()) {
        return candidate.to_string();
    }
    let (stem, extension) = split_extension(candidate);
    let mut n = 2u32;
    loop {
        let next = match extension {
            Some(ext) => format!("{stem}-{n}.{ext}"),
            None => format!("{stem}-{n}"),
        };
        if used.insert(next.to_ascii_lowercase()) {
            return next;
        }
        n += 1;
    }
}

fn split_extension(path: &str) -> (&str, Option<&str>) {
    let file_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    match path[file_start..].rfind('.') {
        Some(offset) if offset > 0 => {
            let dot = file_start + offset;
            (&path[..dot], Some(&path[dot + 1..]))
        }
        _ => (path, None),
    }
}

/// Allocates deterministic asset paths: content dedup first (same bytes = one
/// file, first name wins), then case-insensitive collision suffixes.
#[derive(Debug, Default)]
pub struct AssetNameAllocator {
    by_hash: BTreeMap<String, String>,
    used: BTreeSet<String>,
}

impl AssetNameAllocator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allocate(
        &mut self,
        original_name: Option<&str>,
        media_type: &str,
        bytes: &[u8],
    ) -> String {
        let hash = sha256_hex(bytes);
        if let Some(path) = self.by_hash.get(&hash) {
            return path.clone();
        }
        let candidate = sanitize_asset_file_name(original_name, media_type, bytes);
        let path = unique_asset_path(&candidate, &mut self.used);
        self.by_hash.insert(hash, path.clone());
        path
    }
}

/// The distinct path-referenced `image.source` values of a document (embedded
/// data URIs excluded): the asset set the container packs (rptz §3).
pub fn collect_referenced_paths(ir: &ProjectIr) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    ir.document.for_each_node(&mut |node| {
        if let Some(image) = &node.image {
            if !is_data_uri(&image.source) {
                out.insert(image.source.clone());
            }
        }
    });
    out
}

/// Externalizes every embedded `data:` image into an `assets/` path (the
/// `normalizeToFiles` core). Returns the new files keyed by path; existing
/// path-referenced sources are left untouched.
pub fn externalize_embedded_images(
    ir: &mut ProjectIr,
) -> Result<BTreeMap<String, Vec<u8>>, ImageSourceError> {
    let mut allocator = AssetNameAllocator::new();
    let mut files = BTreeMap::new();
    externalize_node(&mut ir.document, &mut allocator, &mut files)?;
    Ok(files)
}

fn externalize_node(
    node: &mut Node,
    allocator: &mut AssetNameAllocator,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), ImageSourceError> {
    if let Some(image) = &mut node.image {
        if is_data_uri(&image.source) {
            let ImageSource::DataUri {
                media_type,
                payload,
            } = parse_image_source(&image.source)?
            else {
                unreachable!("is_data_uri matched a non-data source")
            };
            let bytes = b64::decode(payload).ok_or(ImageSourceError::InvalidBase64)?;
            let path = allocator.allocate(node.label.as_deref(), media_type, &bytes);
            files.insert(path.clone(), bytes);
            image.source = path;
        }
    }
    if let Some(children) = &mut node.children {
        for child in children {
            externalize_node(child, allocator, files)?;
        }
    }
    if let Some(table) = &mut node.table {
        for row in &mut table.rows {
            for cell in &mut row.cells {
                for child in &mut cell.children {
                    externalize_node(child, allocator, files)?;
                }
            }
        }
    }
    if let Some(repeat) = &mut node.repeat {
        for group in &mut repeat.groups {
            for band in [&mut group.header, &mut group.footer].into_iter().flatten() {
                externalize_node(band, allocator, files)?;
            }
        }
    }
    Ok(())
}

/// The report of [`embed_images`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmbedReport {
    /// Images converted to `data:` URIs.
    pub embedded: usize,
    /// Path sources with no entry in the supplied file map.
    pub missing: Vec<String>,
    /// Path sources whose bytes are not a recognized image type.
    pub unsupported: Vec<String>,
}

/// Embeds path-referenced images into `data:` URIs (the `normalizeToEmbedded`
/// core). Missing files are reported, never guessed; the source is left
/// untouched in both failure cases.
pub fn embed_images(ir: &mut ProjectIr, files: &BTreeMap<String, Vec<u8>>) -> EmbedReport {
    let mut report = EmbedReport::default();
    embed_node(&mut ir.document, files, &mut report);
    report.missing.sort();
    report.missing.dedup();
    report.unsupported.sort();
    report.unsupported.dedup();
    report
}

fn embed_node(node: &mut Node, files: &BTreeMap<String, Vec<u8>>, report: &mut EmbedReport) {
    if let Some(image) = &mut node.image {
        if !is_data_uri(&image.source) {
            match files.get(&image.source) {
                None => report.missing.push(image.source.clone()),
                Some(bytes) => match media_type_for_bytes(bytes) {
                    None => report.unsupported.push(image.source.clone()),
                    Some(media_type) => {
                        image.source = format!("data:{media_type};base64,{}", b64::encode(bytes));
                        report.embedded += 1;
                    }
                },
            }
        }
    }
    if let Some(children) = &mut node.children {
        for child in children {
            embed_node(child, files, report);
        }
    }
    if let Some(table) = &mut node.table {
        for row in &mut table.rows {
            for cell in &mut row.cells {
                for child in &mut cell.children {
                    embed_node(child, files, report);
                }
            }
        }
    }
    if let Some(repeat) = &mut node.repeat {
        for group in &mut repeat.groups {
            for band in [&mut group.header, &mut group.footer].into_iter().flatten() {
                embed_node(band, files, report);
            }
        }
    }
}

/// The migration path for a v1 `assets[]` entry: `assets/<assetId>.<ext>`.
/// Case-insensitive collisions (legal in v1 ids) get the `-2` suffix.
pub fn migrated_asset_path(
    asset_id: &str,
    media_type: &str,
    used: &mut BTreeSet<String>,
) -> String {
    let candidate = format!(
        "assets/{}.{}",
        asset_id,
        extension_for_media_type(media_type)
    );
    unique_asset_path(&candidate, used)
}
