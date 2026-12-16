//! PR8 — the `.rptz` guard matrix (D016 / rptz §6–§7).
//!
//! One named test per documented failure mode. Every rejection is a typed
//! [`ContainerError`]; a malformed container never panics, never writes outside
//! the destination and never allocates beyond the declared/capped size. The
//! deterministic mutation harness (`container_mutation.rs`) explores the same
//! decoder with arbitrary bytes; this file is the human-readable matrix the
//! security audit points at.

use std::collections::{BTreeMap, BTreeSet};

use rpt_core::container::{
    CODEC_DEFLATE, CONTAINER_VERSION, ContainerError, Entry, FLAG_SHA256_TRAILER, MAGIC,
    MAX_ENTRIES, MAX_NAME_LEN, MAX_TOTAL_UNCOMPRESSED, decode, encode, encode_with_trailer,
    reportset_entries,
};
use sha2::{Digest, Sha256};

fn manifest() -> Vec<u8> {
    b"{\n  \"schemaVersion\": \"2\",\n  \"meta\": { \"name\": \"guard fixture\" }\n}\n".to_vec()
}

fn sample() -> Vec<u8> {
    br#"{"rows":[{"name":"a"}]}"#.to_vec()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

struct Raw<'a> {
    name: &'a [u8],
    codec: u8,
    uncompressed_len: u64,
    stored: &'a [u8],
    sha: [u8; 32],
}

impl<'a> Raw<'a> {
    fn new(name: &'a [u8], codec: u8) -> Self {
        Self {
            name,
            codec,
            uncompressed_len: 0,
            stored: &[],
            sha: [0u8; 32],
        }
    }

    fn payload(name: &'a [u8], bytes: &'a [u8], stored: &'a [u8]) -> Self {
        Self {
            name,
            codec: CODEC_DEFLATE,
            uncompressed_len: bytes.len() as u64,
            stored,
            sha: sha256(bytes),
        }
    }
}

/// Builds a container by hand, bypassing every writer guard (decoder tests).
fn build_raw(entries: &[Raw<'_>], trailer: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&CONTAINER_VERSION.to_le_bytes());
    out.push(if trailer { FLAG_SHA256_TRAILER } else { 0 });
    out.push(0);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        out.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        out.extend_from_slice(entry.name);
        out.push(entry.codec);
        out.extend_from_slice(&entry.uncompressed_len.to_le_bytes());
        out.extend_from_slice(&(entry.stored.len() as u64).to_le_bytes());
        out.extend_from_slice(&entry.sha);
    }
    for entry in entries {
        out.extend_from_slice(entry.stored);
    }
    if trailer {
        let digest = sha256(&out);
        out.extend_from_slice(&digest);
    }
    out
}

fn valid() -> Vec<u8> {
    encode(&[Entry::new("report.rpts", manifest())]).expect("the fixture encodes")
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

/// The `uncompressedLen` offset of entry 0 (after magic/version/flags/count,
/// nameLen/name and codec).
fn uncompressed_offset(bytes: &[u8]) -> usize {
    let name_len = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    12 + 2 + name_len + 1
}

#[test]
fn bad_magic_and_truncated_header_are_typed() {
    assert!(matches!(decode(b""), Err(ContainerError::BadMagic)));
    assert!(matches!(decode(b"RPT"), Err(ContainerError::BadMagic)));
    assert!(matches!(
        decode(b"XXXX\x01\x00\x01\x00\x01\x00\x00\x00"),
        Err(ContainerError::BadMagic)
    ));
    // Magic + version only: the fixed header is incomplete.
    assert!(matches!(
        decode(b"RPTZ\x01\x00"),
        Err(ContainerError::TruncatedHeader { .. })
    ));
    // A complete header that promises one entry but carries no table.
    let mut header_only = Vec::from(MAGIC);
    header_only.extend_from_slice(&CONTAINER_VERSION.to_le_bytes());
    header_only.push(0);
    header_only.push(0);
    header_only.extend_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        decode(&header_only),
        Err(ContainerError::TruncatedHeader { .. })
    ));
}

#[test]
fn entry_count_zero_and_4097_are_refused() {
    let bytes = valid();
    for count in [0u32, MAX_ENTRIES + 1] {
        let mut mutated = bytes.clone();
        mutated[8..12].copy_from_slice(&count.to_le_bytes());
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::EntryCountOutOfRange { found }) if found == count
        ));
    }
    assert!(matches!(
        encode(&[]),
        Err(ContainerError::EntryCountOutOfRange { found: 0 })
    ));
}

#[test]
fn future_version_and_reserved_bits_are_refused() {
    let bytes = valid();
    for version in [0u16, 2, u16::MAX] {
        let mut mutated = bytes.clone();
        mutated[4..6].copy_from_slice(&version.to_le_bytes());
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::UnsupportedContainerVersion { found, .. }) if found == version
        ));
    }
    for bit in 1..8 {
        let mut mutated = bytes.clone();
        mutated[6] |= 1 << bit;
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::ReservedBitsSet { .. })
        ));
    }
    let mut reserved = bytes;
    reserved[7] = 1;
    assert!(matches!(
        decode(&reserved),
        Err(ContainerError::ReservedBitsSet { .. })
    ));
}

#[test]
fn name_traversal_and_grammar_violations_are_refused() {
    for name in [
        b"../evil.png".as_slice(),
        b"/absolute.png",
        b"C:\\evil.png",
        b"assets/../evil.png",
        b"assets//evil.png",
        b"assets/a\\b.png",
        b"assets/.hidden",
        b"assets/",
        b"",
    ] {
        let raw = build_raw(&[Raw::new(name, CODEC_DEFLATE)], true);
        assert!(
            matches!(decode(&raw), Err(ContainerError::BadEntryName { .. })),
            "name {name:?} must be a BadEntryName"
        );
    }

    let long_name = vec![b'a'; MAX_NAME_LEN + 1];
    let raw = build_raw(&[Raw::new(&long_name, CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&raw),
        Err(ContainerError::BadEntryName { .. })
    ));

    let invalid_utf8 = build_raw(&[Raw::new(&[0xFF], CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&invalid_utf8),
        Err(ContainerError::BadEntryName { .. })
    ));
}

#[test]
fn unknown_and_duplicate_entries_are_refused() {
    let unknown = build_raw(&[Raw::new(b"notes.txt", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&unknown),
        Err(ContainerError::UnknownEntry { name }) if name == "notes.txt"
    ));

    let duplicate = build_raw(
        &[
            Raw::new(b"report.rpts", CODEC_DEFLATE),
            Raw::new(b"report.rpts", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&duplicate),
        Err(ContainerError::DuplicateEntry { name }) if name == "report.rpts"
    ));

    let duplicate_asset = build_raw(
        &[
            Raw::new(b"report.rpts", CODEC_DEFLATE),
            Raw::new(b"assets/a.png", CODEC_DEFLATE),
            Raw::new(b"assets/a.png", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&duplicate_asset),
        Err(ContainerError::DuplicateEntry { name }) if name == "assets/a.png"
    ));
}

#[test]
fn missing_manifest_and_bad_order_are_refused() {
    let no_manifest = build_raw(&[Raw::new(b"assets/a.png", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&no_manifest),
        Err(ContainerError::MissingEntry { name }) if name == "report.rpts"
    ));

    let sample_first = build_raw(
        &[
            Raw::new(b"sample-data.json", CODEC_DEFLATE),
            Raw::new(b"report.rpts", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&sample_first),
        Err(ContainerError::BadEntryOrder { .. })
    ));

    let unsorted = build_raw(
        &[
            Raw::new(b"report.rpts", CODEC_DEFLATE),
            Raw::new(b"assets/b.png", CODEC_DEFLATE),
            Raw::new(b"assets/a.png", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&unsorted),
        Err(ContainerError::BadEntryOrder { .. })
    ));
}

#[test]
fn unknown_codec_is_refused() {
    for codec in [0u8, 2, 255] {
        let raw = build_raw(&[Raw::new(b"report.rpts", codec)], true);
        assert!(matches!(
            decode(&raw),
            Err(ContainerError::UnknownCodec { codec: found, .. }) if found == codec
        ));
    }
}

#[test]
fn expansion_cap_is_checked_before_decompression() {
    let mut over_cap = Raw::new(b"report.rpts", CODEC_DEFLATE);
    over_cap.uncompressed_len = MAX_TOTAL_UNCOMPRESSED + 1;
    let raw = build_raw(&[over_cap], true);
    assert!(matches!(
        decode(&raw),
        Err(ContainerError::EntryTooLarge {
            declared,
            cap: MAX_TOTAL_UNCOMPRESSED,
            ..
        }) if declared > MAX_TOTAL_UNCOMPRESSED
    ));
}

#[test]
fn declared_size_at_u64_max_is_refused_before_any_allocation() {
    let mut first = Raw::new(b"report.rpts", CODEC_DEFLATE);
    first.uncompressed_len = u64::MAX;
    let mut second = Raw::new(b"assets/a.png", CODEC_DEFLATE);
    second.uncompressed_len = 1;
    let raw = build_raw(&[first, second], true);
    assert!(matches!(
        decode(&raw),
        Err(ContainerError::EntryTooLarge {
            declared: u64::MAX,
            ..
        })
    ));
}

#[test]
fn checksums_and_truncation_are_loud() {
    let bytes = valid();

    let mut bad_entry_sha = bytes.clone();
    // entry sha starts after 12 (header) + 2 (nameLen) + 11 (name) + 1 (codec)
    // + 8 (uncompressedLen) + 8 (storedLen).
    bad_entry_sha[12 + 2 + 11 + 1 + 8 + 8] ^= 0x01;
    assert!(matches!(
        decode(&bad_entry_sha),
        Err(ContainerError::ChecksumMismatch { name }) if name == "report.rpts"
    ));

    let mut bad_trailer = bytes.clone();
    *bad_trailer.last_mut().unwrap() ^= 0x01;
    assert!(matches!(
        decode(&bad_trailer),
        Err(ContainerError::ChecksumMismatch { name }) if name == "trailer"
    ));

    let truncated_payload = &bytes[..bytes.len() - 1];
    assert!(matches!(
        decode(truncated_payload),
        Err(ContainerError::TruncatedPayload { .. })
    ));

    let truncated_trailer = &bytes[..12];
    assert!(matches!(
        decode(truncated_trailer),
        Err(ContainerError::TruncatedTrailer { .. })
    ));
}

#[test]
fn length_claims_must_match_the_deflate_stream() {
    let bytes = valid();
    let offset = uncompressed_offset(&bytes);

    let mut declared_bigger = bytes.clone();
    let declared = u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    write_u64(&mut declared_bigger, offset, declared + 1);
    assert!(matches!(
        decode(&declared_bigger),
        Err(ContainerError::LengthMismatch { .. })
    ));

    let mut declared_smaller = bytes;
    write_u64(&mut declared_smaller, offset, declared - 1);
    assert!(matches!(
        decode(&declared_smaller),
        Err(ContainerError::ExpansionExceeded { .. })
    ));
}

#[test]
fn trailing_bytes_and_invalid_compression_are_refused() {
    let mut trailerless = encode_with_trailer(&[Entry::new("report.rpts", manifest())], false)
        .expect("the fixture encodes");
    trailerless.extend_from_slice(b"junk");
    assert!(matches!(
        decode(&trailerless),
        Err(ContainerError::TrailingBytes { .. })
    ));

    let invalid = build_raw(
        &[Raw::payload(
            b"report.rpts",
            b"x",
            &[0xFF, 0xFF, 0xFF, 0xFF],
        )],
        true,
    );
    assert!(matches!(
        decode(&invalid),
        Err(ContainerError::Compression { .. })
    ));
}

#[test]
fn missing_asset_files_fail_with_the_full_list() {
    let referenced: BTreeSet<String> = ["assets/a.png", "assets/b.png"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut assets = BTreeMap::new();
    assets.insert("assets/b.png".to_string(), vec![1u8]);
    match reportset_entries(&manifest(), Some(&sample()), &referenced, &assets) {
        Err(ContainerError::MissingFiles { paths }) => {
            assert_eq!(paths, ["assets/a.png"]);
        }
        other => panic!("expected MissingFiles, got {other:?}"),
    }
}
