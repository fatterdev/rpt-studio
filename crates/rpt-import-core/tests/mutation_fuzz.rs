//! PR11 — deterministic mutation fuzz for the seven importers and the Crystal
//! decode surface (D018).
//!
//! Stable Rust, fixed seed, fixed schedule: every run is reproducible on all
//! three OSes and bounded in time. Nightly `cargo-fuzz` is deliberately not
//! required (a `fuzz/` target, if ever added, stays optional — see
//! `docs/SAVE-LOAD.md`).
//!
//! What is proven:
//! - No importer panics on truncated, bit-flipped, byte-overwritten, spliced,
//!   non-UTF8 or purely random input; a panic is caught and reported with the
//!   offending seed/mutation.
//! - Every rejection is a typed [`rpt_import_core::ImportError`] (`code`,
//!   `sourceRef`, `message` non-empty, `code` in a documented family) — never a
//!   silent empty document.
//! - Every successful import validates as v2 and reports at most documented
//!   capability gaps: an `Open` row must carry a catalog id from
//!   `docs/LOSS-MAP.md` and a message (D018: "Open is a defect with an id").
//!   The pinned corpus still requires zero `Open` rows (`tests/fidelity.rs`).
//! - The Crystal reader (`rpt_reader::Rpt::read`) is fuzzed as the importer's
//!   decode boundary; a decoded model goes through `import_crystal` under the
//!   same assertions.
//! - A 1 MiB "huge" document per XML importer stays inside a wall-clock and
//!   peak-allocation ceiling.
//!
//! Failures found here are pinned as `regression_*` tests at the bottom.

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rpt_import_core::{
    BirtImportOptions, CrystalImportOptions, FrxImportOptions, ImportedProject, JrxmlImportOptions,
    MrtImportOptions, RdlImportOptions, RepxImportOptions, import_birt, import_crystal, import_frx,
    import_jrxml, import_mrt, import_rdl, import_repx,
};

/// The v2 producer contract (`rpt_core::v2::validate_errors`); local so the
/// harness does not pull the shared test helpers (and their unrelated lint
/// surface) into this target.
fn validate(ir: &rpt_core::v2::ProjectIr) {
    rpt_core::v2::validate_errors(ir).unwrap_or_else(|errors| panic!("v2 validation: {errors:?}"));
}

// ── peak-allocation probe (one test per binary, process-wide counters) ───────
struct CountingAllocator;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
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

fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let baseline = LIVE.load(Ordering::Relaxed);
    PEAK.store(baseline, Ordering::Relaxed);
    let value = f();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    (value, peak)
}

// ── deterministic PRNG ───────────────────────────────────────────────────────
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

// ── importers under fuzz ─────────────────────────────────────────────────────
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Importer {
    Birt,
    Frx,
    Jrxml,
    Mrt,
    Rdl,
    Repx,
    Crystal,
}

const IMPORTERS: [Importer; 7] = [
    Importer::Birt,
    Importer::Frx,
    Importer::Jrxml,
    Importer::Mrt,
    Importer::Rdl,
    Importer::Repx,
    Importer::Crystal,
];

impl Importer {
    fn id(self) -> &'static str {
        match self {
            Self::Birt => "birt",
            Self::Frx => "frx",
            Self::Jrxml => "jrxml",
            Self::Mrt => "mrt",
            Self::Rdl => "rdl",
            Self::Repx => "repx",
            Self::Crystal => "crystal",
        }
    }
}

fn run_importer(
    importer: Importer,
    bytes: &[u8],
) -> Result<ImportedProject, rpt_import_core::ImportError> {
    let source = format!("fuzz/{}", importer.id());
    match importer {
        Importer::Birt => import_birt(
            bytes,
            &BirtImportOptions {
                source_name: source,
            },
        ),
        Importer::Frx => import_frx(
            bytes,
            &FrxImportOptions {
                source_name: source,
            },
        ),
        Importer::Jrxml => import_jrxml(
            bytes,
            &JrxmlImportOptions {
                source_name: source,
            },
        ),
        Importer::Mrt => import_mrt(
            bytes,
            &MrtImportOptions {
                source_name: source,
            },
        ),
        Importer::Rdl => import_rdl(
            bytes,
            &RdlImportOptions {
                source_name: source,
            },
        ),
        Importer::Repx => import_repx(
            bytes,
            &RepxImportOptions {
                source_name: source,
            },
        ),
        Importer::Crystal => {
            // The Crystal importer's input is a decoded model; the reader is the
            // decoder boundary the fuzz must exercise first.
            let report = rpt_reader::Rpt::read(bytes).map_err(|err| {
                rpt_import_core::ImportError::new(
                    "import.invalid-source",
                    "source",
                    format!("{err}"),
                )
            })?;
            import_crystal(
                report.report(),
                &CrystalImportOptions {
                    source_name: source,
                    decode_notes: Vec::new(),
                },
            )
        }
    }
}

// ── seeds ────────────────────────────────────────────────────────────────────
const CORPUS: [(&str, &str); 7] = [
    ("birt", "birt/order-summary.rptdesign"),
    ("frx", "frx/order-summary.frx"),
    ("jrxml", "jrxml/order-summary.jrxml"),
    ("mrt", "mrt/order-summary.mrt"),
    ("mrt-json", "mrt/order-summary-json.mrt"),
    ("rdl", "rdl/order-summary.rdl"),
    ("repx", "repx/employee-list.repx"),
];

fn sample_path(relative: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/").to_string() + relative
}

fn corpus_seeds() -> Vec<(&'static str, Vec<u8>)> {
    CORPUS
        .iter()
        .map(|(name, relative)| {
            let path = sample_path(relative);
            let bytes =
                std::fs::read(&path).unwrap_or_else(|error| panic!("corpus seed {path}: {error}"));
            (*name, bytes)
        })
        .collect()
}

/// A local-only Crystal `.rpt` joins the seed set when present (the corpus file
/// is not committed; the harness never fails because it is absent).
fn crystal_seeds() -> Vec<(&'static str, Vec<u8>)> {
    let dir = sample_path("crystal");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) == Some("rpt")
            && let Ok(bytes) = std::fs::read(&path)
        {
            out.push(("crystal-local", bytes));
        }
    }
    out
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

fn insert_bytes(input: &[u8], offset: usize, value: &[u8]) -> Vec<u8> {
    let mut out = input.to_vec();
    let at = offset.min(out.len());
    out.splice(at..at, value.iter().copied());
    out
}

fn delete_span(input: &[u8], offset: usize, len: usize) -> Vec<u8> {
    let mut out = input.to_vec();
    let at = offset.min(out.len());
    let end = (at + len).min(out.len());
    out.drain(at..end);
    out
}

/// The non-UTF8 byte shapes a truncated transfer or a legacy code page leaves
/// behind: a lone continuation byte, a broken 2-byte sequence, a lone 0xFF and
/// a UTF-16 BOM.
const NON_UTF8: [&[u8]; 4] = [&[0xFF], &[0xC3, 0x28], &[0x80, 0x80], &[0xFF, 0xFE]];

fn deterministic_mutations(seed: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();

    for len in 0..=seed.len().min(48) {
        out.push(("truncate-prefix", truncate(seed, len)));
    }
    let stride = (seed.len() / 48).max(1);
    for len in (0..=seed.len()).step_by(stride) {
        out.push(("truncate-stride", truncate(seed, len)));
    }

    let bit_stride = (seed.len() / 64).max(1);
    for offset in (0..seed.len()).step_by(bit_stride) {
        for bit in [0u32, 3, 7] {
            out.push(("flip-bit", flip_bit(seed, offset, bit)));
        }
    }

    let byte_stride = (seed.len() / 32).max(1);
    for offset in (0..seed.len()).step_by(byte_stride) {
        for value in [0x00u8, 0x01, 0x7F, 0xFF] {
            out.push(("overwrite", overwrite(seed, offset, value)));
        }
    }

    for offset in [0, 1, 2, 5, 16, seed.len() / 2, seed.len()] {
        for bytes in NON_UTF8 {
            out.push(("non-utf8", insert_bytes(seed, offset, bytes)));
        }
        out.push(("delete", delete_span(seed, offset, 1)));
    }
    for len in [2, 3, 7, 16, 64, 512] {
        out.push(("delete-span", delete_span(seed, seed.len() / 3, len)));
    }

    out
}

fn random_mutations(seed: &[u8], rng: &mut Rng, iterations: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let mut bytes = seed.to_vec();
        for _ in 0..(1 + rng.below(6)) {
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
                    let len = 1 + rng.below(32.min(bytes.len() - offset));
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
const CODE_PREFIXES: [&str; 3] = ["import.", "decode.", "style."];

/// The catalogued `loss.*` ids of `docs/LOSS-MAP.md` (D018: "Open is a defect
/// with an id"). A successful mutated import may still report a documented
/// capability gap as `Open` (the inline fixtures pin those shapes), but it may
/// never invent an id or report a silent, message-less row.
fn documented_catalog_ids() -> std::collections::BTreeSet<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/LOSS-MAP.md");
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("the LOSS-MAP catalog at {path}: {error}"));
    let mut ids = std::collections::BTreeSet::new();
    for token in text
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'))
    {
        if token.starts_with("loss.") && token.len() > "loss.".len() {
            ids.insert(token.to_string());
        }
    }
    assert!(
        ids.len() > 10,
        "the LOSS-MAP scan found only {} catalog ids; the doc shape changed",
        ids.len()
    );
    ids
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

fn catalog() -> &'static std::collections::BTreeSet<String> {
    static CATALOG: std::sync::OnceLock<std::collections::BTreeSet<String>> =
        std::sync::OnceLock::new();
    CATALOG.get_or_init(documented_catalog_ids)
}

fn check_outcome(label: &str, importer: Importer, input: &[u8]) {
    let outcome = catch_unwind(AssertUnwindSafe(|| run_importer(importer, input)));
    let result = match outcome {
        Ok(result) => result,
        Err(_) => panic!(
            "{label}/{}: importer panicked on {} ({} bytes)",
            importer.id(),
            hex_prefix(input),
            input.len()
        ),
    };
    match result {
        Err(error) => {
            assert!(
                !error.code.is_empty(),
                "{label}/{}: an empty error code",
                importer.id()
            );
            assert!(
                CODE_PREFIXES
                    .iter()
                    .any(|prefix| error.code.starts_with(prefix)),
                "{label}/{}: undocumented error code {:?}",
                importer.id(),
                error.code
            );
            assert!(
                !error.source_ref.is_empty(),
                "{label}/{}: an empty sourceRef for {}",
                importer.id(),
                error.code
            );
            assert!(
                !error.message.is_empty(),
                "{label}/{}: an empty message for {}",
                importer.id(),
                error.code
            );
        }
        Ok(project) => {
            validate(&project.ir);
            for loss in &project.ir.losses {
                if loss.status != rpt_core::LossStatus::Open {
                    continue;
                }
                assert!(
                    catalog().contains(&loss.catalog_id),
                    "{label}/{}: Open row with an uncatalogued id {:?}",
                    importer.id(),
                    loss.catalog_id
                );
                assert!(
                    loss.message
                        .as_deref()
                        .is_some_and(|message| !message.is_empty()),
                    "{label}/{}: Open row {:?} has no message (silent drop)",
                    importer.id(),
                    loss.catalog_id
                );
            }
            let expected = if importer == Importer::Crystal {
                "crystal"
            } else {
                importer.id()
            };
            assert_eq!(
                project.ir.meta.importer.as_deref(),
                Some(expected),
                "{label}/{}: meta.importer",
                importer.id()
            );
        }
    }
}

/// Injects a 1 MiB unknown element before the document's closing root tag: a
/// structurally valid document with a huge payload, which every XML importer
/// must handle in bounded time and memory (accept or fail typed, never hang).
fn huge_xml(seed: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(seed).into_owned();
    let mut payload = String::from("<HugeFuzz>");
    payload.push_str(&"a".repeat(1024 * 1024));
    payload.push_str("</HugeFuzz>");
    match text.rfind("</") {
        Some(at) => {
            let mut out = String::with_capacity(text.len() + payload.len());
            out.push_str(&text[..at]);
            out.push_str(&payload);
            out.push_str(&text[at..]);
            out.into_bytes()
        }
        None => seed.to_vec(),
    }
}

// ── the harness ──────────────────────────────────────────────────────────────
#[test]
fn deterministic_mutation_fuzz_is_typed_bounded_and_panic_free() {
    let started = Instant::now();
    let mut rng = Rng::new(0x1A2B_3C4D_5E6F_0007);
    let mut inputs = 0usize;

    let mut seeds = corpus_seeds();
    seeds.extend(crystal_seeds());

    for (name, seed) in &seeds {
        let mutations = deterministic_mutations(seed)
            .into_iter()
            .enumerate()
            .map(|(index, (kind, bytes))| (format!("{name}/{kind}#{index}"), bytes))
            .chain(
                random_mutations(seed, &mut rng, 200)
                    .into_iter()
                    .enumerate()
                    .map(|(index, bytes)| (format!("{name}/random-{index}"), bytes)),
            );
        for (label, mutated) in mutations {
            for importer in IMPORTERS {
                check_outcome(&label, importer, &mutated);
            }
            inputs += 1;
        }
    }

    // Pure noise: every length class, every importer.
    for index in 0..120 {
        let len = rng.below(1025);
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push(rng.byte());
        }
        for importer in IMPORTERS {
            check_outcome(&format!("noise-{index}"), importer, &bytes);
        }
        inputs += 1;
    }

    // The deep-nesting shape: rejected before the recursive parser runs (PR11
    // found the roxmltree stack overflow here; the guard is shared).
    let deep = format!("{}x{}", "<n>".repeat(200), "</n>".repeat(200));
    for importer in IMPORTERS {
        let result = catch_unwind(AssertUnwindSafe(|| run_importer(importer, deep.as_bytes())));
        let expected = if importer == Importer::Crystal {
            // Crystal is binary: the reader rejects the XML bytes before the
            // importer's XML guard is relevant.
            "import.invalid-source"
        } else {
            "decode.depth-exceeded"
        };
        match result {
            Ok(Err(error)) => assert_eq!(
                error.code,
                expected,
                "{}: deep nesting is a typed failure",
                importer.id()
            ),
            Ok(Ok(_)) => panic!("{}: a 200-level XML must not import", importer.id()),
            Err(_) => panic!("{}: the parser overflowed on deep nesting", importer.id()),
        }
    }
    inputs += 1;

    // The huge-document shape: bounded time and allocation, accept or fail
    // typed. 1 MiB of element text is far below any parser blow-up, and a
    // 128 MiB peak ceiling proves there is no quadratic copy.
    for (name, seed) in &seeds {
        let huge = huge_xml(seed);
        for importer in IMPORTERS {
            let (result, peak) =
                measure(|| catch_unwind(AssertUnwindSafe(|| run_importer(importer, &huge))));
            assert!(
                result.is_ok(),
                "{name}/{}: importer panicked on the 1 MiB document",
                importer.id()
            );
            assert!(
                peak <= 128 * 1024 * 1024,
                "{name}/{}: the 1 MiB document allocated {peak} bytes",
                importer.id()
            );
        }
    }

    let elapsed = started.elapsed();
    println!(
        "importer mutation fuzz: {inputs} inputs × {} importers, {} seeds, {:.2?}",
        IMPORTERS.len(),
        seeds.len(),
        elapsed
    );
    assert!(
        elapsed < Duration::from_secs(180),
        "the bounded fuzz run took {elapsed:?}; a pathological input must fail, not hang"
    );
}

// ── regressions found by the harness ─────────────────────────────────────────
// (Empty today: no panic, no untyped rejection, no invalid v2 document and no
// Open ledger row was produced. Every new failure gets a pinned test here with
// the exact bytes that triggered it.)
