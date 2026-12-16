//! WP17 — `.rptz` codec acceptance: normative layout, round-trip, manifest
//! byte-identity, asset set, determinism, corruption and every §6 guard.

use std::collections::{BTreeMap, BTreeSet};

use rpt_core::container::{
    ASSETS_PREFIX, CODEC_DEFLATE, CONTAINER_VERSION, ContainerError, Entry, FLAG_SHA256_TRAILER,
    MAGIC, MAX_ENTRIES, MAX_NAME_LEN, MAX_TOTAL_UNCOMPRESSED, decode, encode, encode_with_trailer,
    probe, reportset_entries,
};
use sha2::{Digest, Sha256};

fn manifest() -> Vec<u8> {
    b"{\n  \"schemaVersion\": \"2\",\n  \"formatting\": \"kept exactly\"\n}\n".to_vec()
}

fn sample_data() -> Vec<u8> {
    br#"{"rows":[{"name":"a","amount":1}]}"#.to_vec()
}

fn png() -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]
}

fn reportset() -> Vec<Entry> {
    vec![
        Entry::new("report.rpts", manifest()),
        Entry::new("sample-data.json", sample_data()),
        Entry::new("assets/logo.png", png()),
        Entry::new("assets/Company Logo.PNG", vec![9, 9, 9]),
    ]
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[derive(Debug)]
struct Row {
    name: String,
    codec: u8,
    uncompressed_len: u64,
    stored_len: u64,
    sha: [u8; 32],
    uncompressed_offset: usize,
    stored_offset: usize,
    sha_offset: usize,
    payload_offset: usize,
}

/// Parses a valid container's header + entry table (test-side, no guards).
fn parse_rows(bytes: &[u8]) -> Vec<Row> {
    assert_eq!(&bytes[..4], b"RPTZ");
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut pos = 12;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let name_len = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2;
        let name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .unwrap()
            .to_string();
        pos += name_len;
        let codec = bytes[pos];
        pos += 1;
        let uncompressed_offset = pos;
        let uncompressed_len = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
        pos += 8;
        let stored_offset = pos;
        let stored_len = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
        pos += 8;
        let sha_offset = pos;
        let mut sha = [0u8; 32];
        sha.copy_from_slice(&bytes[pos..pos + 32]);
        pos += 32;
        rows.push(Row {
            name,
            codec,
            uncompressed_len,
            stored_len,
            sha,
            uncompressed_offset,
            stored_offset,
            sha_offset,
            payload_offset: 0,
        });
    }
    for row in &mut rows {
        row.payload_offset = pos;
        pos += row.stored_len as usize;
    }
    rows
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

#[test]
fn round_trip_preserves_the_manifest_byte_for_byte() {
    // Deliberately not valid JSON/UTF-8: the codec must never parse or rewrite.
    let manifest = b"\x00\xffnot json\r\n{\"x\":1}   ".to_vec();
    let entries = vec![Entry::new("report.rpts", manifest.clone())];
    let bytes = encode(&entries).unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded, entries);
    assert_eq!(decoded[0].bytes, manifest);
}

#[test]
fn empty_entry_bytes_round_trip() {
    let entries = vec![
        Entry::new("report.rpts", Vec::new()),
        Entry::new("assets/empty.png", Vec::new()),
    ];
    let bytes = encode(&entries).unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.len(), 2);
    assert!(decoded.iter().all(|entry| entry.bytes.is_empty()));
}

#[test]
fn round_trip_full_reportset_in_fixed_order() {
    let entries = vec![
        Entry::new("assets/z.png", vec![9]),
        Entry::new("sample-data.json", sample_data()),
        Entry::new("report.rpts", manifest()),
        Entry::new("assets/A.png", vec![1]),
        Entry::new("assets/a.png", vec![2]),
    ];
    let bytes = encode(&entries).unwrap();
    let decoded = decode(&bytes).unwrap();
    let names: Vec<&str> = decoded.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "report.rpts",
            "sample-data.json",
            "assets/A.png",
            "assets/a.png",
            "assets/z.png",
        ]
    );
    assert_eq!(decoded[0].bytes, manifest());
    assert_eq!(decoded[2].bytes, vec![1]);
}

#[test]
fn header_and_entry_table_are_normative() {
    let entries = reportset();
    let bytes = encode(&entries).unwrap();
    assert_eq!(&bytes[..4], b"RPTZ");
    assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1);
    assert_eq!(bytes[6], FLAG_SHA256_TRAILER);
    assert_eq!(bytes[7], 0);
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
        entries.len() as u32
    );

    let rows = parse_rows(&bytes);
    assert_eq!(rows[0].name, "report.rpts");
    assert_eq!(rows[0].codec, CODEC_DEFLATE);
    assert_eq!(rows[0].uncompressed_len, manifest().len() as u64);
    assert_eq!(rows[0].sha, sha256(&manifest()));
    for row in &rows {
        assert_eq!(row.codec, CODEC_DEFLATE);
        assert!(
            row.stored_len > 0,
            "every entry carries a raw DEFLATE payload"
        );
    }
    // Payloads are contiguous and the trailer is exactly the last 32 bytes.
    for pair in rows.windows(2) {
        assert_eq!(
            pair[0].payload_offset + pair[0].stored_len as usize,
            pair[1].payload_offset
        );
    }
    let last = rows.last().unwrap();
    assert_eq!(
        last.payload_offset + last.stored_len as usize + 32,
        bytes.len()
    );
    assert_eq!(
        &bytes[bytes.len() - 32..],
        sha256(&bytes[..bytes.len() - 32]).as_slice()
    );
}

#[test]
fn minimal_container_layout_is_byte_exact() {
    let entries = vec![Entry::new("report.rpts", manifest())];
    let bytes = encode(&entries).unwrap();
    assert_eq!(&bytes[0..4], b"RPTZ");
    assert_eq!(&bytes[4..6], &1u16.to_le_bytes());
    assert_eq!(bytes[6], FLAG_SHA256_TRAILER);
    assert_eq!(bytes[7], 0);
    assert_eq!(&bytes[8..12], &1u32.to_le_bytes());
    assert_eq!(&bytes[12..14], &11u16.to_le_bytes(), "nameLen = 11");
    assert_eq!(&bytes[14..25], b"report.rpts");
    assert_eq!(bytes[25], CODEC_DEFLATE);
    assert_eq!(
        u64::from_le_bytes(bytes[26..34].try_into().unwrap()),
        manifest().len() as u64
    );
    let stored = u64::from_le_bytes(bytes[34..42].try_into().unwrap());
    assert_eq!(&bytes[42..74], &sha256(&manifest()));
    assert!(stored > 0, "the entry carries a raw DEFLATE stream");
    assert_eq!(74 + stored as usize + 32, bytes.len());
}

#[test]
fn encode_is_deterministic_and_canonicalizes_input_order() {
    let entries = reportset();
    let first = encode(&entries).unwrap();
    let second = encode(&entries).unwrap();
    assert_eq!(first, second, "same toolchain must yield the same bytes");

    let mut reversed = entries.clone();
    reversed.reverse();
    assert_eq!(encode(&reversed).unwrap(), first);
}

#[test]
fn trailer_flag_defaults_on_and_trailerless_files_are_read() {
    let entries = reportset();
    let with = encode(&entries).unwrap();
    let without = encode_with_trailer(&entries, false).unwrap();
    assert_eq!(with[6], FLAG_SHA256_TRAILER);
    assert_eq!(without[6], 0);
    assert_eq!(without.len() + 32, with.len());
    let decoded_with = decode(&with).unwrap();
    let decoded_without = decode(&without).unwrap();
    assert_eq!(decoded_with, decoded_without);
    assert_eq!(decoded_with.len(), entries.len());
    assert_eq!(decoded_with[0].bytes, manifest());
}

#[test]
fn probe_checks_magic_and_supported_version() {
    let bytes = encode(&reportset()).unwrap();
    assert!(probe(&bytes));
    assert!(probe(&bytes[..6]));
    assert!(!probe(b""));
    assert!(!probe(b"RPT"));
    assert!(!probe(b"XXXX\x01\x00"));

    let mut future = bytes.clone();
    future[4..6].copy_from_slice(&2u16.to_le_bytes());
    assert!(!probe(&future));
}

#[test]
fn future_and_zero_versions_are_refused_loudly() {
    let bytes = encode(&reportset()).unwrap();
    for version in [0u16, 2, u16::MAX] {
        let mut mutated = bytes.clone();
        mutated[4..6].copy_from_slice(&version.to_le_bytes());
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::UnsupportedContainerVersion {
                found,
                supported: CONTAINER_VERSION,
            }) if found == version
        ));
    }
}

#[test]
fn reserved_flag_bits_and_reserved_byte_are_refused() {
    let bytes = encode(&reportset()).unwrap();
    for bit in 1..8 {
        let mut mutated = bytes.clone();
        mutated[6] |= 1 << bit;
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::ReservedBitsSet { .. })
        ));
    }
    let mut mutated = bytes;
    mutated[7] = 1;
    assert!(matches!(
        decode(&mutated),
        Err(ContainerError::ReservedBitsSet { .. })
    ));
}

#[test]
fn entry_count_limits_are_enforced_both_ways() {
    assert!(matches!(
        encode(&[]),
        Err(ContainerError::EntryCountOutOfRange { found: 0 })
    ));

    let mut too_many = vec![Entry::new("report.rpts", manifest())];
    for index in 0..MAX_ENTRIES {
        too_many.push(Entry::new(format!("assets/a{index:04}"), vec![0]));
    }
    assert_eq!(too_many.len(), MAX_ENTRIES as usize + 1);
    assert!(matches!(
        encode(&too_many),
        Err(ContainerError::EntryCountOutOfRange { found }) if found == MAX_ENTRIES + 1
    ));

    let bytes = encode(&reportset()).unwrap();
    for count in [0u32, MAX_ENTRIES + 1] {
        let mut mutated = bytes.clone();
        mutated[8..12].copy_from_slice(&count.to_le_bytes());
        assert!(matches!(
            decode(&mutated),
            Err(ContainerError::EntryCountOutOfRange { found }) if found == count
        ));
    }
}

#[test]
fn the_4096_entry_boundary_is_accepted() {
    let mut entries = vec![Entry::new("report.rpts", manifest())];
    for index in 0..MAX_ENTRIES - 1 {
        entries.push(Entry::new(format!("assets/a{index:04}"), vec![index as u8]));
    }
    assert_eq!(entries.len(), MAX_ENTRIES as usize);
    let bytes = encode(&entries).unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.len(), MAX_ENTRIES as usize);
    assert_eq!(decoded[0].bytes, manifest());
}

#[test]
fn entry_names_obey_the_grammar_and_the_1024_byte_cap() {
    let long_ok = format!(
        "{ASSETS_PREFIX}{}",
        "a".repeat(MAX_NAME_LEN - ASSETS_PREFIX.len())
    );
    assert_eq!(long_ok.len(), MAX_NAME_LEN);
    let bytes = encode(&[
        Entry::new("report.rpts", manifest()),
        Entry::new(long_ok, vec![1]),
    ])
    .unwrap();
    assert_eq!(decode(&bytes).unwrap().len(), 2);

    let too_long = format!(
        "{ASSETS_PREFIX}{}",
        "a".repeat(MAX_NAME_LEN - ASSETS_PREFIX.len() + 1)
    );
    assert!(matches!(
        encode(&[
            Entry::new("report.rpts", manifest()),
            Entry::new(too_long, vec![1]),
        ]),
        Err(ContainerError::BadEntryName { .. })
    ));

    for name in [
        "",
        "../evil.png",
        "/absolute.png",
        "C:\\evil.png",
        "assets/../evil.png",
        "assets//evil.png",
        "assets/a\\b.png",
        "assets/.hidden",
        "assets/",
    ] {
        let result = encode(&[
            Entry::new("report.rpts", manifest()),
            Entry::new(name, vec![1]),
        ]);
        assert!(
            matches!(result, Err(ContainerError::BadEntryName { .. })),
            "name {name:?} must be a BadEntryName, got {result:?}"
        );
    }

    for name in ["assets/a b.png", "assets/a~b-c_d.png", "assets/UPPER.PNG"] {
        let bytes = encode(&[
            Entry::new("report.rpts", manifest()),
            Entry::new(name, vec![1]),
        ])
        .unwrap();
        assert_eq!(decode(&bytes).unwrap()[1].name, name);
    }
}

#[test]
fn unknown_names_duplicates_and_missing_manifest_are_refused() {
    for name in ["notes.txt", "logo.png", "assets"] {
        let result = encode(&[
            Entry::new("report.rpts", manifest()),
            Entry::new(name, vec![1]),
        ]);
        assert!(
            matches!(result, Err(ContainerError::UnknownEntry { .. })),
            "name {name:?} must be UnknownEntry, got {result:?}"
        );
    }

    assert!(matches!(
        encode(&[
            Entry::new("report.rpts", manifest()),
            Entry::new("assets/a.png", vec![1]),
            Entry::new("assets/a.png", vec![2]),
        ]),
        Err(ContainerError::DuplicateEntry { .. })
    ));

    assert!(matches!(
        encode(&[Entry::new("assets/a.png", vec![1])]),
        Err(ContainerError::MissingEntry { name }) if name == "report.rpts"
    ));
}

#[test]
fn decode_refuses_unknown_names_and_codecs() {
    let unknown = build_raw(&[Raw::new(b"notes.txt", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&unknown),
        Err(ContainerError::UnknownEntry { name }) if name == "notes.txt"
    ));

    let codec = build_raw(&[Raw::new(b"report.rpts", 2)], true);
    assert!(matches!(
        decode(&codec),
        Err(ContainerError::UnknownCodec { name, codec: 2 }) if name == "report.rpts"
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
}

#[test]
fn decode_refuses_bad_names_and_truncated_tables() {
    let empty_name = build_raw(&[Raw::new(b"", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&empty_name),
        Err(ContainerError::BadEntryName { .. })
    ));

    let long_name = vec![b'a'; MAX_NAME_LEN + 1];
    let too_long = build_raw(&[Raw::new(&long_name, CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&too_long),
        Err(ContainerError::BadEntryName { .. })
    ));

    let invalid_utf8 = build_raw(&[Raw::new(&[0xFF], CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&invalid_utf8),
        Err(ContainerError::BadEntryName { .. })
    ));

    let traversal = build_raw(&[Raw::new(b"../evil", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&traversal),
        Err(ContainerError::BadEntryName { .. })
    ));

    let mut trailerless = encode_with_trailer(&reportset(), false).unwrap();
    trailerless.truncate(12);
    assert!(matches!(
        decode(&trailerless),
        Err(ContainerError::TruncatedHeader { .. })
    ));
}

#[test]
fn decode_refuses_bad_order_and_missing_manifest() {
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

    let unsorted_assets = build_raw(
        &[
            Raw::new(b"report.rpts", CODEC_DEFLATE),
            Raw::new(b"assets/b.png", CODEC_DEFLATE),
            Raw::new(b"assets/a.png", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&unsorted_assets),
        Err(ContainerError::BadEntryOrder { .. })
    ));

    let sample_late = build_raw(
        &[
            Raw::new(b"report.rpts", CODEC_DEFLATE),
            Raw::new(b"assets/a.png", CODEC_DEFLATE),
            Raw::new(b"sample-data.json", CODEC_DEFLATE),
        ],
        true,
    );
    assert!(matches!(
        decode(&sample_late),
        Err(ContainerError::BadEntryOrder { .. })
    ));

    let no_manifest = build_raw(&[Raw::new(b"assets/a.png", CODEC_DEFLATE)], true);
    assert!(matches!(
        decode(&no_manifest),
        Err(ContainerError::MissingEntry { name }) if name == "report.rpts"
    ));
}

#[test]
fn entry_sha256_and_trailer_corruption_are_loud() {
    let bytes = encode(&reportset()).unwrap();
    let rows = parse_rows(&bytes);

    let mut bad_entry_sha = bytes.clone();
    bad_entry_sha[rows[0].sha_offset] ^= 0x01;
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
}

#[test]
fn payload_corruption_and_truncation_are_loud() {
    let bytes = encode(&[Entry::new("report.rpts", manifest())]).unwrap();
    let rows = parse_rows(&bytes);

    let mut corrupt = bytes.clone();
    corrupt[rows[0].payload_offset + 3] ^= 0xFF;
    match decode(&corrupt) {
        Err(ContainerError::Compression { .. }) | Err(ContainerError::ChecksumMismatch { .. }) => {}
        other => panic!("expected a loud corruption error, got {other:?}"),
    }

    let truncated = &bytes[..bytes.len() - 1];
    assert!(matches!(
        decode(truncated),
        Err(ContainerError::TruncatedPayload { .. })
    ));

    let short = &bytes[..12];
    assert!(matches!(
        decode(short),
        Err(ContainerError::TruncatedTrailer { .. })
    ));
}

#[test]
fn stored_and_uncompressed_lengths_must_be_consistent() {
    let entries = vec![Entry::new("report.rpts", manifest())];

    let bytes = encode(&entries).unwrap();
    let rows = parse_rows(&bytes);
    let mut too_long = bytes.clone();
    write_u64(&mut too_long, rows[0].stored_offset, rows[0].stored_len + 1);
    assert!(matches!(
        decode(&too_long),
        Err(ContainerError::TruncatedPayload { .. })
    ));

    let mut too_short = bytes.clone();
    write_u64(
        &mut too_short,
        rows[0].stored_offset,
        rows[0].stored_len - 1,
    );
    assert!(matches!(
        decode(&too_short),
        Err(ContainerError::TrailingBytes { .. })
    ));

    let mut declared_bigger = bytes.clone();
    write_u64(
        &mut declared_bigger,
        rows[0].uncompressed_offset,
        rows[0].uncompressed_len + 1,
    );
    assert!(matches!(
        decode(&declared_bigger),
        Err(ContainerError::LengthMismatch { .. })
    ));

    let mut declared_smaller = bytes;
    write_u64(
        &mut declared_smaller,
        rows[0].uncompressed_offset,
        rows[0].uncompressed_len - 1,
    );
    assert!(matches!(
        decode(&declared_smaller),
        Err(ContainerError::ExpansionExceeded { .. })
    ));
}

#[test]
fn the_expansion_cap_is_checked_before_decompression() {
    let bytes = encode(&[Entry::new("report.rpts", manifest())]).unwrap();
    let rows = parse_rows(&bytes);

    let mut over_cap = bytes.clone();
    write_u64(
        &mut over_cap,
        rows[0].uncompressed_offset,
        MAX_TOTAL_UNCOMPRESSED + 1,
    );
    assert!(matches!(
        decode(&over_cap),
        Err(ContainerError::EntryTooLarge {
            declared,
            cap: MAX_TOTAL_UNCOMPRESSED,
            ..
        }) if declared > MAX_TOTAL_UNCOMPRESSED
    ));

    let mut two = encode(&[
        Entry::new("report.rpts", manifest()),
        Entry::new("assets/a.png", vec![1]),
    ])
    .unwrap();
    let rows = parse_rows(&two);
    write_u64(
        &mut two,
        rows[0].uncompressed_offset,
        MAX_TOTAL_UNCOMPRESSED / 2,
    );
    write_u64(
        &mut two,
        rows[1].uncompressed_offset,
        MAX_TOTAL_UNCOMPRESSED / 2 + 1,
    );
    assert!(matches!(
        decode(&two),
        Err(ContainerError::EntryTooLarge { .. })
    ));
}

#[test]
fn actual_expansion_is_bounded_by_the_declared_size() {
    let payload = vec![0u8; 1024 * 1024];
    let bytes = encode(&[Entry::new("report.rpts", payload)]).unwrap();
    let rows = parse_rows(&bytes);

    let mut lying = bytes;
    write_u64(&mut lying, rows[0].uncompressed_offset, 1024);
    assert!(matches!(
        decode(&lying),
        Err(ContainerError::ExpansionExceeded { declared: 1024, .. })
    ));
}

#[test]
fn concatenated_streams_inside_one_entry_are_refused() {
    let entries = vec![Entry::new("report.rpts", manifest())];
    let bytes = encode_with_trailer(&entries, false).unwrap();
    let rows = parse_rows(&bytes);
    let frame_len = rows[0].stored_len as usize;

    let mut concatenated = bytes[..rows[0].payload_offset].to_vec();
    concatenated.extend_from_slice(&bytes[rows[0].payload_offset..]);
    concatenated.extend_from_slice(&bytes[rows[0].payload_offset..]);
    write_u64(
        &mut concatenated,
        rows[0].stored_offset,
        (frame_len * 2) as u64,
    );
    assert!(matches!(
        decode(&concatenated),
        Err(ContainerError::TrailingBytes { .. })
    ));
}

#[test]
fn zlib_wrapped_streams_are_refused() {
    // The container mandates raw DEFLATE (RFC 1951): a zlib wrapper (RFC 1950)
    // is a different framing and must be rejected loudly.
    let zlib = miniz_oxide::deflate::compress_to_vec_zlib(&manifest(), 9);
    let raw = build_raw(
        &[Raw {
            name: b"report.rpts",
            codec: CODEC_DEFLATE,
            uncompressed_len: manifest().len() as u64,
            stored: &zlib,
            sha: sha256(&manifest()),
        }],
        true,
    );
    assert!(decode(&raw).is_err(), "a zlib wrapper is not a raw stream");
}

#[test]
fn trailing_garbage_is_refused() {
    let mut trailerless = encode_with_trailer(&reportset(), false).unwrap();
    trailerless.extend_from_slice(b"junk");
    assert!(matches!(
        decode(&trailerless),
        Err(ContainerError::TrailingBytes { .. })
    ));

    let mut with_trailer = encode(&reportset()).unwrap();
    with_trailer.extend_from_slice(b"junk");
    assert!(matches!(
        decode(&with_trailer),
        Err(ContainerError::TrailingBytes { .. })
    ));
}

#[test]
fn reportset_entries_include_referenced_assets_only() {
    let referenced: BTreeSet<String> = ["assets/z.png", "assets/a.png"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut assets = BTreeMap::new();
    assets.insert("assets/z.png".to_string(), vec![9u8]);
    assets.insert("assets/a.png".to_string(), vec![1u8]);
    assets.insert("assets/unreferenced.png".to_string(), vec![7u8]);

    let entries = reportset_entries(&manifest(), Some(&sample_data()), &referenced, &assets)
        .expect("the referenced files exist");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "report.rpts",
            "sample-data.json",
            "assets/a.png",
            "assets/z.png",
        ]
    );
    assert_eq!(entries[0].bytes, manifest());
    assert_eq!(entries[1].bytes, sample_data());
    assert_eq!(entries[3].bytes, vec![9u8]);

    let decoded = decode(&encode(&entries).unwrap()).unwrap();
    assert_eq!(decoded, entries);

    let without_sample = reportset_entries(&manifest(), None, &referenced, &assets).unwrap();
    let names: Vec<&str> = without_sample
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["report.rpts", "assets/a.png", "assets/z.png"]);
}

#[test]
fn missing_asset_files_fail_with_the_full_list() {
    let referenced: BTreeSet<String> = ["assets/a.png", "assets/b.png", "assets/c.png"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mut assets = BTreeMap::new();
    assets.insert("assets/b.png".to_string(), vec![1u8]);

    match reportset_entries(&manifest(), None, &referenced, &assets) {
        Err(ContainerError::MissingFiles { paths }) => {
            assert_eq!(paths, ["assets/a.png", "assets/c.png"]);
        }
        other => panic!("expected MissingFiles, got {other:?}"),
    }

    for name in ["logo.png", "report.rpts", "sample-data.json"] {
        let outside: BTreeSet<String> = [name].into_iter().map(str::to_string).collect();
        let mut outside_assets = BTreeMap::new();
        outside_assets.insert(name.to_string(), vec![1u8]);
        assert!(
            matches!(
                reportset_entries(&manifest(), Some(&sample_data()), &outside, &outside_assets),
                Err(ContainerError::UnknownEntry { name: found }) if found == name
            ),
            "{name:?} is not a referenced asset path"
        );
    }
}

#[test]
fn empty_and_short_inputs_are_bad_magic_or_truncated_header() {
    assert!(matches!(decode(b""), Err(ContainerError::BadMagic)));
    assert!(matches!(decode(b"RPT"), Err(ContainerError::BadMagic)));
    assert!(matches!(
        decode(b"XXXX\x01\x00\x01\x00\x01\x00\x00\x00"),
        Err(ContainerError::BadMagic)
    ));
    assert!(matches!(
        decode(b"RPTZ\x01\x00"),
        Err(ContainerError::TruncatedHeader { .. })
    ));
}
