//! PR11 — deterministic mutation fuzz for the `.rptz` decoder (D018).
//!
//! The harness is plain stable Rust (`cargo test`), not a nightly-only
//! `cargo-fuzz` target: a fixed PRNG seed and a fixed iteration schedule make
//! every run reproducible on all three OSes, and the run is bounded by
//! construction (small seeds, capped mutation counts).
//!
//! What is proven:
//! - `decode`/`probe` never panic on truncated, bit-flipped, byte-overwritten,
//!   spliced or purely random input (a panic is caught and reported with the
//!   offending bytes).
//! - Every rejection is a typed [`ContainerError`]; a successful decode is
//!   re-encodable and stays inside the §6 caps.
//! - The decompression-bomb shapes are rejected before or while allocating at
//!   most the declared size: a counting allocator pins the peak allocation of
//!   the declared-size and cap-rejection cases.
//! - The whole run stays inside a generous wall-clock ceiling (a pathological
//!   blow-up fails loudly instead of hanging CI).
//!
//! Failures found by this harness are pinned as `regression_*` tests at the
//! bottom of the file.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use rpt_core::container::{
    CONTAINER_VERSION, ContainerError, Entry, MAGIC, MAX_TOTAL_UNCOMPRESSED, decode, encode,
    encode_with_trailer, probe,
};
use sha2::{Digest, Sha256};

// ── peak-allocation probe ────────────────────────────────────────────────────
// This test binary runs exactly one test, so the process-wide counters describe
// that test's allocations. `PEAK` tracks the maximum live byte count.
struct CountingAllocator;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn note_alloc(size: usize) {
    let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Runs `f` and returns its value plus the peak live allocation above the
/// baseline.
fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let baseline = LIVE.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let value = f();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    (value, peak)
}

// ── deterministic PRNG (xorshift64*) ─────────────────────────────────────────
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next() % bound as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }
}

// ── seeds ────────────────────────────────────────────────────────────────────
fn manifest() -> Vec<u8> {
    br#"{
  "schemaVersion": "2",
  "layout": "positioned",
  "meta": { "name": "Mutation fixture" },
  "fields": [],
  "document": { "id": "root", "kind": "section" }
}
"#
    .to_vec()
}

fn png() -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]
}

/// A 48 KiB pseudo-random payload: poorly compressible, so the seed carries
/// multi-block DEFLATE streams (not only tiny single-block ones).
fn noisy(len: usize) -> Vec<u8> {
    let mut rng = Rng::new(0x5EED_1234_ABCD_0001);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(rng.byte());
    }
    out
}

fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let manifest_only = encode(&[Entry::new("report.rpts", manifest())]).expect("seed encodes");
    let reportset = encode(&[
        Entry::new("report.rpts", manifest()),
        Entry::new(
            "sample-data.json",
            br#"{"customer":{"name":"Ada"}}"#.to_vec(),
        ),
        Entry::new("assets/logo.png", png()),
        Entry::new("assets/Company Logo.PNG", vec![9, 9, 9]),
    ])
    .expect("seed encodes");
    let trailerless =
        encode_with_trailer(&[Entry::new("report.rpts", manifest())], false).expect("seed encodes");
    let noisy_entry = encode(&[
        Entry::new("report.rpts", manifest()),
        Entry::new("assets/noise.bin", noisy(48 * 1024)),
    ])
    .expect("seed encodes");
    vec![
        ("manifest-only", manifest_only),
        ("reportset", reportset),
        ("trailerless", trailerless),
        ("noisy-asset", noisy_entry),
    ]
}

// ── mutations ────────────────────────────────────────────────────────────────
fn truncate(input: &[u8], len: usize) -> Vec<u8> {
    input[..len.min(input.len())].to_vec()
}

fn flip_bit(input: &[u8], offset: usize, bit: u32) -> Vec<u8> {
    let mut out = input.to_vec();
    if offset < out.len() {
        out[offset] ^= 1 << bit;
    }
    out
}

fn overwrite(input: &[u8], offset: usize, value: u8) -> Vec<u8> {
    let mut out = input.to_vec();
    if offset < out.len() {
        out[offset] = value;
    }
    out
}

fn insert_byte(input: &[u8], offset: usize, value: u8) -> Vec<u8> {
    let mut out = input.to_vec();
    let at = offset.min(out.len());
    out.insert(at, value);
    out
}

fn delete_span(input: &[u8], offset: usize, len: usize) -> Vec<u8> {
    let mut out = input.to_vec();
    let at = offset.min(out.len());
    let end = (at + len).min(out.len());
    out.drain(at..end);
    out
}

/// Every deterministic mutation of one seed (the schedule is fixed).
fn deterministic_mutations(seed: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();

    // Truncation: every length up to 64, then a stride through the file and the
    // exact boundaries around the header/table/trailer.
    for len in 0..=seed.len().min(64) {
        out.push(("truncate-prefix", truncate(seed, len)));
    }
    let stride = (seed.len() / 64).max(1);
    for len in (0..=seed.len()).step_by(stride) {
        out.push(("truncate-stride", truncate(seed, len)));
    }
    for delta in 1..=4 {
        out.push((
            "truncate-tail",
            truncate(seed, seed.len().saturating_sub(delta)),
        ));
    }

    // Single-bit flips on a deterministic sample of offsets, one per byte class
    // (low, middle, high bit) so the header, lengths and payloads are covered.
    let bit_stride = (seed.len() / 96).max(1);
    for offset in (0..seed.len()).step_by(bit_stride) {
        for bit in [0u32, 3, 7] {
            out.push(("flip-bit", flip_bit(seed, offset, bit)));
        }
    }

    // Byte overwrites: the values a corrupt writer or a bad transfer produces.
    let byte_stride = (seed.len() / 48).max(1);
    for offset in (0..seed.len()).step_by(byte_stride) {
        for value in [0x00u8, 0x01, 0x7F, 0xFF] {
            out.push(("overwrite", overwrite(seed, offset, value)));
        }
    }

    // Insertions/deletions: length fields and payload boundaries shift.
    for offset in [0, 1, 4, 6, 8, 11, 12, seed.len() / 2, seed.len()] {
        out.push(("insert", insert_byte(seed, offset, 0xFF)));
        out.push(("delete", delete_span(seed, offset, 1)));
    }
    for len in [2, 3, 7, 16, 32] {
        out.push(("delete-span", delete_span(seed, seed.len() / 3, len)));
    }
    out
}

/// Seeded random mutations: 1..=6 operations per iteration.
fn random_mutations(seed: &[u8], rng: &mut Rng, iterations: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let mut bytes = seed.to_vec();
        let ops = 1 + rng.below(6);
        for _ in 0..ops {
            match rng.below(5) {
                0 if !bytes.is_empty() => {
                    let offset = rng.below(bytes.len());
                    bytes[offset] ^= 1 << rng.below(8);
                }
                1 if !bytes.is_empty() => {
                    let offset = rng.below(bytes.len());
                    bytes[offset] = rng.byte();
                }
                2 => {
                    let offset = rng.below(bytes.len() + 1);
                    bytes.insert(offset, rng.byte());
                }
                3 if !bytes.is_empty() => {
                    let offset = rng.below(bytes.len());
                    let len = 1 + rng.below(16.min(bytes.len() - offset));
                    bytes.drain(offset..offset + len);
                }
                _ => {
                    let len = rng.below(bytes.len() + 1);
                    bytes.truncate(len);
                }
            }
        }
        out.push(bytes);
    }
    out
}

// ── assertions ───────────────────────────────────────────────────────────────
/// Exhaustive match: every rejection is one of the typed §7 variants. This
/// function has no wildcard arm on purpose — a new variant must be classified
/// here, so the harness never treats an untyped failure as a pass.
fn error_kind(error: &ContainerError) -> &'static str {
    match error {
        ContainerError::BadMagic => "BadMagic",
        ContainerError::UnsupportedContainerVersion { .. } => "UnsupportedContainerVersion",
        ContainerError::ReservedBitsSet { .. } => "ReservedBitsSet",
        ContainerError::EntryCountOutOfRange { .. } => "EntryCountOutOfRange",
        ContainerError::BadEntryName { .. } => "BadEntryName",
        ContainerError::UnknownEntry { .. } => "UnknownEntry",
        ContainerError::DuplicateEntry { .. } => "DuplicateEntry",
        ContainerError::MissingEntry { .. } => "MissingEntry",
        ContainerError::BadEntryOrder { .. } => "BadEntryOrder",
        ContainerError::UnknownCodec { .. } => "UnknownCodec",
        ContainerError::EntryTooLarge { .. } => "EntryTooLarge",
        ContainerError::PayloadTooLarge { .. } => "PayloadTooLarge",
        ContainerError::TruncatedHeader { .. } => "TruncatedHeader",
        ContainerError::TruncatedPayload { .. } => "TruncatedPayload",
        ContainerError::TruncatedTrailer { .. } => "TruncatedTrailer",
        ContainerError::LengthMismatch { .. } => "LengthMismatch",
        ContainerError::ExpansionExceeded { .. } => "ExpansionExceeded",
        ContainerError::ChecksumMismatch { .. } => "ChecksumMismatch",
        ContainerError::TrailingBytes { .. } => "TrailingBytes",
        ContainerError::Compression { .. } => "Compression",
        ContainerError::MissingFiles { .. } => "MissingFiles",
    }
}

fn hex_prefix(bytes: &[u8]) -> String {
    let mut out = String::new();
    for byte in bytes.iter().take(24) {
        out.push_str(&format!("{byte:02x}"));
    }
    if bytes.len() > 24 {
        out.push('…');
    }
    out
}

fn check_input(label: &str, input: &[u8]) {
    // `probe` is the importer contract: a bool for any bytes, never a panic.
    let probed = std::panic::catch_unwind(|| probe(input));
    assert!(
        probed.is_ok(),
        "{label}: probe panicked on {} ({} bytes)",
        hex_prefix(input),
        input.len()
    );

    let outcome = std::panic::catch_unwind(|| decode(input));
    let result = match outcome {
        Ok(result) => result,
        Err(_) => panic!(
            "{label}: decode panicked on {} ({} bytes)",
            hex_prefix(input),
            input.len()
        ),
    };

    match result {
        Err(error) => {
            let kind = error_kind(&error);
            assert!(
                !kind.is_empty() && !error.to_string().is_empty(),
                "{label}: an empty typed error"
            );
        }
        Ok(entries) => {
            // A mutation that still decodes must be a structurally valid
            // container: re-encoding its entries succeeds, the manifest is
            // present, the total stays inside the expansion cap, and the
            // re-encoded bytes decode to the same entries.
            let total: u64 = entries.iter().map(|entry| entry.bytes.len() as u64).sum();
            assert!(
                total <= MAX_TOTAL_UNCOMPRESSED,
                "{label}: decoded {total} uncompressed bytes, above the cap"
            );
            assert!(
                entries.iter().any(|entry| entry.name == "report.rpts"),
                "{label}: a decoded container without report.rpts"
            );
            let reencoded = encode(&entries)
                .unwrap_or_else(|error| panic!("{label}: re-encode failed: {error}"));
            let round_trip = decode(&reencoded)
                .unwrap_or_else(|error| panic!("{label}: re-decode failed: {error}"));
            assert_eq!(
                round_trip, entries,
                "{label}: decode/encode is not idempotent"
            );
        }
    }
}

// ── raw container builder (for the bomb shapes) ──────────────────────────────
fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// One-entry trailerless container with an arbitrary table record. `payload` is
/// the exact stored DEFLATE stream; `declared` and `sha` are the table claims.
fn raw_container(declared: u64, payload: &[u8], sha: &[u8; 32]) -> Vec<u8> {
    let name = b"report.rpts";
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&CONTAINER_VERSION.to_le_bytes());
    out.push(0); // no trailer
    out.push(0);
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(name);
    out.push(1); // deflate
    out.extend_from_slice(&declared.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(sha);
    out.extend_from_slice(payload);
    out
}

/// A valid trailerless container for a real payload (reused for patching).
fn valid_trailerless(entry_bytes: &[u8]) -> Vec<u8> {
    encode_with_trailer(&[Entry::new("report.rpts", entry_bytes.to_vec())], false)
        .expect("the seed encodes")
}

/// Finds the `uncompressedLen` field of entry 0 (after magic/version/flags/count
/// and the name record) and patches it.
fn patch_declared(bytes: &mut [u8], declared: u64) {
    let mut pos = 12;
    let name_len = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
    pos += 2 + name_len + 1; // name + codec
    bytes[pos..pos + 8].copy_from_slice(&declared.to_le_bytes());
}

// ── the harness ──────────────────────────────────────────────────────────────
#[test]
fn deterministic_mutation_fuzz_is_typed_bounded_and_panic_free() {
    let started = Instant::now();
    let mut rng = Rng::new(0x0D15_EA5E_5EED_0001);
    let mut inputs = 0usize;

    for (name, seed) in seeds() {
        let label = |kind: &str| format!("{name}/{kind}");
        for (kind, mutated) in deterministic_mutations(&seed) {
            check_input(&label(kind), &mutated);
            inputs += 1;
        }
        for (index, mutated) in random_mutations(&seed, &mut rng, 400)
            .into_iter()
            .enumerate()
        {
            check_input(&format!("{name}/random-{index}"), &mutated);
            inputs += 1;
        }
    }

    // Pure noise: no valid header at all, every length class.
    for index in 0..500 {
        let len = rng.below(2049);
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push(rng.byte());
        }
        check_input(&format!("noise-{index}"), &bytes);
        inputs += 1;
    }

    // The RPTZ magic alone, and magic + version: the shortest interesting
    // prefixes.
    check_input("magic", &MAGIC);
    check_input(
        "magic-version",
        &[MAGIC.as_slice(), &CONTAINER_VERSION.to_le_bytes()].concat(),
    );
    inputs += 2;

    // ── decompression-bomb shapes ────────────────────────────────────────────
    // 1. Declared size far below the real expansion: the decoder stops at the
    //    declared buffer (ExpansionExceeded) and never allocates more than it.
    let one_mib = vec![0u8; 1024 * 1024];
    let mut bomb = valid_trailerless(&one_mib);
    patch_declared(&mut bomb, 512 * 1024);
    let (result, peak) = measure(|| decode(&bomb));
    assert!(
        matches!(result, Err(ContainerError::ExpansionExceeded { .. })),
        "an expansion above the declared size is loud: {result:?}"
    );
    assert!(
        peak <= 2 * 1024 * 1024,
        "the declared-size buffer bounds the expansion attempt (peak {peak} bytes)"
    );

    // 2. Declared size above the real payload: LengthMismatch, still bounded by
    //    the declared size (no retry loop, no unbounded growth).
    let mut short = valid_trailerless(&one_mib);
    patch_declared(&mut short, 64 * 1024 * 1024);
    let (result, peak) = measure(|| decode(&short));
    assert!(
        matches!(result, Err(ContainerError::LengthMismatch { .. })),
        "a declared size above the payload is loud: {result:?}"
    );
    assert!(
        peak <= 64 * 1024 * 1024 + 2 * 1024 * 1024,
        "the declared size bounds the allocation (peak {peak} bytes)"
    );

    // 3. Declared size above the 256 MiB cap: rejected from the table, before
    //    any decompression buffer exists.
    let payload = vec![0u8; 1024];
    let sha = sha256(&payload);
    let over_cap = raw_container(MAX_TOTAL_UNCOMPRESSED + 1, b"\x03\x00", &sha);
    let (result, peak) = measure(|| decode(&over_cap));
    assert!(
        matches!(result, Err(ContainerError::EntryTooLarge { .. })),
        "the expansion cap is checked before decompression: {result:?}"
    );
    assert!(
        peak <= 1024 * 1024,
        "a cap rejection allocates almost nothing (peak {peak} bytes)"
    );

    // 4. Entry count above the 4096 cap: rejected from the header.
    let mut too_many = valid_trailerless(&one_mib);
    too_many[8..12].copy_from_slice(&(4097u32).to_le_bytes());
    let (result, peak) = measure(|| decode(&too_many));
    assert!(
        matches!(result, Err(ContainerError::EntryCountOutOfRange { .. })),
        "the entry count cap is loud: {result:?}"
    );
    assert!(
        peak <= 1024 * 1024,
        "a count rejection allocates almost nothing (peak {peak} bytes)"
    );

    // 5. A huge stored length: the table is walked and the payload is checked
    //    against the file size before any slice is formed. On 64-bit the length
    //    fits `usize` and the range check reports TruncatedPayload; on 32-bit
    //    the same record is PayloadTooLarge. Both are typed, neither allocates.
    let mut huge_stored = valid_trailerless(&one_mib);
    {
        let mut pos = 12;
        let name_len = u16::from_le_bytes([huge_stored[pos], huge_stored[pos + 1]]) as usize;
        pos += 2 + name_len + 1 + 8; // name + codec + uncompressedLen
        huge_stored[pos..pos + 8].copy_from_slice(&(1u64 << 40).to_le_bytes());
    }
    let (result, peak) = measure(|| decode(&huge_stored));
    assert!(
        matches!(
            result,
            Err(ContainerError::TruncatedPayload { .. } | ContainerError::PayloadTooLarge { .. })
        ),
        "an oversized stored length is loud: {result:?}"
    );
    assert!(
        peak <= 1024 * 1024,
        "a stored-length rejection allocates almost nothing (peak {peak} bytes)"
    );

    // ── the bounded run ──────────────────────────────────────────────────────
    let elapsed = started.elapsed();
    println!(
        "container mutation fuzz: {inputs} inputs, {} seeds, {:.2?}",
        seeds().len(),
        elapsed
    );
    assert!(
        elapsed.as_secs() < 120,
        "the bounded fuzz run took {elapsed:?}; a pathological input must fail, not hang"
    );
}

// ── regressions found by the harness ─────────────────────────────────────────
// (Empty today: the harness found no panic and no untyped rejection. Every new
// failure gets a pinned test here with the exact bytes that triggered it.)
