//! PR11 — deterministic mutation fuzz for the neutral data-model parsers
//! (D019 / DM2): JSON Schema, JSON sample, XSD, XML sample, CSV, TSV and the
//! dataset descriptor.
//!
//! The harness is stable Rust with a fixed seed and a fixed schedule; it is
//! bounded by construction and pins typed failures, no panic and bounded
//! memory/time. Huge CSV/XML/JSON shapes are generated here (the PR11 mission's
//! "huge" class); deep nesting exercises the documented `MODEL_MAX_DEPTH`
//! guard instead of a stack overflow.

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rpt_model_core::{ModelFormat, parse_model};

// ── peak-allocation probe (one test per binary) ──────────────────────────────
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

// ── seeds ────────────────────────────────────────────────────────────────────
const SEEDS: [(&str, &str); 6] = [
    ("csv", "models/orders.csv"),
    ("xsd", "models/order.xsd"),
    ("xsd-dataset", "models/report.dataset.xsd"),
    ("xml", "models/order.xml"),
    ("json-schema", "models/orders.schema.json"),
    ("json-sample", "models/orders.sample.json"),
];

fn sample_path(relative: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/").to_string() + relative
}

fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mut out: Vec<(&'static str, Vec<u8>)> = SEEDS
        .iter()
        .map(|(name, relative)| {
            let path = sample_path(relative);
            let bytes =
                std::fs::read(&path).unwrap_or_else(|error| panic!("model seed {path}: {error}"));
            (*name, bytes)
        })
        .collect();
    out.push((
        "dataset",
        std::fs::read(sample_path("models/orders.dataset.json")).expect("dataset seed"),
    ));
    out.push(("tsv", b"name\tqty\nWidget\t2\nGadget\t5\n".to_vec()));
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

fn check(label: &str, format: ModelFormat, input: &[u8]) {
    let outcome = catch_unwind(AssertUnwindSafe(|| parse_model(format, input)));
    let result = match outcome {
        Ok(result) => result,
        Err(_) => panic!(
            "{label}/{}: parser panicked on {} ({} bytes)",
            format.id(),
            hex_prefix(input),
            input.len()
        ),
    };
    match result {
        Err(error) => {
            assert!(
                !error.code.is_empty() && error.code.contains('.'),
                "{label}/{}: undocumented error code {:?}",
                format.id(),
                error.code
            );
            assert!(
                !error.message.is_empty(),
                "{label}/{}: an empty message for {}",
                format.id(),
                error.code
            );
        }
        Ok(model) => {
            assert_eq!(
                model.version,
                rpt_core::v2::MODEL_VERSION,
                "{label}/{}: model version",
                format.id()
            );
            // The model must serialize (the wasm facade hands it over as JSON).
            serde_json::to_string(&model).unwrap_or_else(|error| {
                panic!(
                    "{label}/{}: the model does not serialize: {error}",
                    format.id()
                )
            });
        }
    }
}

// ── huge shapes ──────────────────────────────────────────────────────────────
fn huge_csv() -> Vec<u8> {
    let mut out = String::from("id,name,qty,price\n");
    for row in 0..100_000u32 {
        out.push_str(&format!(
            "{row},Widget {row},{},{}.50\n",
            row % 97,
            row % 13
        ));
    }
    out.into_bytes()
}

fn huge_xml() -> Vec<u8> {
    let mut out = String::from("<orders>");
    for row in 0..40_000u32 {
        out.push_str(&format!(
            "<order id=\"{row}\"><name>Widget {row}</name><qty>{}</qty></order>",
            row % 97
        ));
    }
    out.push_str("</orders>");
    out.into_bytes()
}

fn huge_json() -> Vec<u8> {
    let mut out = String::from("[");
    for row in 0..25_000u32 {
        if row > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"id\":{row},\"name\":\"Widget {row}\",\"qty\":{},\"ok\":true}}",
            row % 97
        ));
    }
    out.push(']');
    out.into_bytes()
}

fn deep_xml(depth: usize) -> Vec<u8> {
    let mut out = String::new();
    for _ in 0..depth {
        out.push_str("<n>");
    }
    out.push('x');
    for _ in 0..depth {
        out.push_str("</n>");
    }
    out.into_bytes()
}

fn deep_json(depth: usize) -> Vec<u8> {
    let mut out = "1".to_string();
    for _ in 0..depth {
        out = format!("{{\"n\":{out}}}");
    }
    out.into_bytes()
}

// ── the harness ──────────────────────────────────────────────────────────────
#[test]
fn deterministic_mutation_fuzz_is_typed_bounded_and_panic_free() {
    let started = Instant::now();
    let mut rng = Rng::new(0x00D9_0A15_5EED_0001);
    let mut inputs = 0usize;
    let seeds = seeds();

    for (name, seed) in &seeds {
        let mutations = deterministic_mutations(seed)
            .into_iter()
            .enumerate()
            .map(|(index, (kind, bytes))| (format!("{name}/{kind}#{index}"), bytes))
            .chain(
                random_mutations(seed, &mut rng, 150)
                    .into_iter()
                    .enumerate()
                    .map(|(index, bytes)| (format!("{name}/random-{index}"), bytes)),
            );
        for (label, mutated) in mutations {
            for format in ModelFormat::ALL {
                check(&label, format, &mutated);
            }
            inputs += 1;
        }
    }

    // Pure noise: every length class, every format.
    for index in 0..100 {
        let len = rng.below(1025);
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push(rng.byte());
        }
        for format in ModelFormat::ALL {
            check(&format!("noise-{index}"), format, &bytes);
        }
        inputs += 1;
    }

    // The huge class: CSV/XML/JSON around 1-3 MiB, accepted in bounded time
    // and memory (the parsers build a model proportional to the input).
    let huge: [(&str, ModelFormat, Vec<u8>); 3] = [
        ("huge-csv", ModelFormat::Csv, huge_csv()),
        ("huge-xml", ModelFormat::XmlSample, huge_xml()),
        ("huge-json", ModelFormat::JsonSample, huge_json()),
    ];
    for (name, format, bytes) in &huge {
        let started_huge = Instant::now();
        let (result, peak) =
            measure(|| catch_unwind(AssertUnwindSafe(|| parse_model(*format, bytes))));
        assert!(result.is_ok(), "{name}: the parser panicked");
        let parsed = result.unwrap();
        assert!(
            parsed.is_ok(),
            "{name}: the generated shape must parse: {:?}",
            parsed.err()
        );
        let elapsed = started_huge.elapsed();
        assert!(
            elapsed < Duration::from_secs(30),
            "{name}: {} MiB took {elapsed:?}",
            bytes.len() / (1024 * 1024)
        );
        assert!(
            peak <= 256 * 1024 * 1024,
            "{name}: {} MiB input allocated {peak} bytes",
            bytes.len() / (1024 * 1024)
        );
        println!(
            "{name}: {} bytes, {:.2?}, peak {:.1} MiB",
            bytes.len(),
            elapsed,
            peak as f64 / (1024.0 * 1024.0)
        );
    }

    // Deep nesting: the documented depth guard fails typed; it never recurses
    // without a bound.
    for (name, format, bytes) in [
        ("deep-xml", ModelFormat::XmlSample, deep_xml(2_000)),
        ("deep-json", ModelFormat::JsonSample, deep_json(2_000)),
        ("deep-xsd", ModelFormat::Xsd, deep_xml(2_000)),
    ] {
        println!("{name}: parsing {} bytes", bytes.len());
        let (result, peak) =
            measure(|| catch_unwind(AssertUnwindSafe(|| parse_model(format, &bytes))));
        assert!(
            result.is_ok(),
            "{name}: the parser panicked on deep nesting"
        );
        assert!(
            result.unwrap().is_err(),
            "{name}: deep nesting must fail typed, never produce a truncated model"
        );
        assert!(
            peak <= 64 * 1024 * 1024,
            "{name}: deep nesting allocated {peak} bytes"
        );
    }

    let elapsed = started.elapsed();
    println!(
        "model mutation fuzz: {inputs} inputs × {} formats, {} seeds, {:.2?}",
        ModelFormat::ALL.len(),
        seeds.len(),
        elapsed
    );
    assert!(
        elapsed < Duration::from_secs(180),
        "the bounded fuzz run took {elapsed:?}; a pathological input must fail, not hang"
    );
}

// ── regressions found by the harness ─────────────────────────────────────────
// (Empty today: no panic, no untyped rejection. Every new failure gets a pinned
// test here with the exact bytes that triggered it.)
