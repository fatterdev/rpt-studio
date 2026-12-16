//! Local corpus probe: decode + import every `.rpt` in a directory and report
//! the D018 ledger state (Open rows are defects). Not shipped; used to exercise
//! real-world report corpora that cannot be committed.
//!
//! usage: cargo run -p rpt-import-core --example probe_corpus -- <dir>

use std::collections::BTreeMap;

use rpt_core::LossStatus;
use rpt_import_core::{CrystalImportOptions, import_crystal};

fn main() {
    let dir = std::env::args().nth(1).expect("usage: probe_corpus <dir>");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rpt"))
        .collect();
    files.sort();
    println!("corpus: {} reports in {dir}", files.len());

    let mut ok = 0usize;
    let mut failed = 0usize;
    let mut open: BTreeMap<String, usize> = BTreeMap::new();
    let mut oos: BTreeMap<String, usize> = BTreeMap::new();
    let mut diagnostics: BTreeMap<String, usize> = BTreeMap::new();
    let mut detail: Vec<String> = Vec::new();
    let mut open_messages: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();

    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let bytes = std::fs::read(path).expect("read report");
        let report = match rpt_reader::Rpt::read(&bytes[..]) {
            Ok(report) => report,
            Err(err) => {
                failed += 1;
                failures.push(format!("{name}: decode: {err}"));
                continue;
            }
        };
        let notes = Vec::new();
        let imported = match import_crystal(
            report.report(),
            &CrystalImportOptions {
                source_name: name.clone(),
                decode_notes: notes,
            },
        ) {
            Ok(imported) => imported,
            Err(err) => {
                failed += 1;
                failures.push(format!("{name}: {err}"));
                continue;
            }
        };
        if let Err(errors) = rpt_core::v2::validate_errors(&imported.ir) {
            failed += 1;
            failures.push(format!("{name}: validation: {errors:?}"));
            continue;
        }
        ok += 1;
        for diagnostic in &imported.diagnostics {
            *diagnostics.entry(diagnostic.code.clone()).or_default() += 1;
        }
        for loss in &imported.ir.losses {
            let bucket = match loss.status {
                LossStatus::Open => &mut open,
                LossStatus::OutOfScope => &mut oos,
            };
            *bucket.entry(loss.catalog_id.clone()).or_default() += 1;
            if loss.status == LossStatus::Open {
                let message = loss.message.as_deref().unwrap_or("");
                let key = format!("{} | {}", loss.catalog_id, message);
                let entry = open_messages.entry(key).or_insert((0, name.clone()));
                entry.0 += 1;
            }
            if loss.status == LossStatus::Open && detail.len() < 20 {
                detail.push(format!(
                    "{name}: {} at {}: {}",
                    loss.catalog_id,
                    loss.source_ref,
                    loss.message.as_deref().unwrap_or("")
                ));
            }
        }
    }

    println!("\nimported ok: {ok}  failed: {failed}");
    if !failures.is_empty() {
        println!("\nfailures:");
        for failure in &failures {
            println!("  {failure}");
        }
    }
    println!(
        "\nledger rows: open={} outOfScope={}",
        sum(&open),
        sum(&oos)
    );
    if !open.is_empty() {
        println!("\nOPEN (defects):");
        for (id, count) in &open {
            println!("  {id}: {count}");
        }
    }
    if !oos.is_empty() {
        println!("\noutOfScope:");
        for (id, count) in &oos {
            println!("  {id}: {count}");
        }
    }
    if !diagnostics.is_empty() {
        println!("\ndiagnostics:");
        for (id, count) in &diagnostics {
            println!("  {id}: {count}");
        }
    }
    if !detail.is_empty() {
        println!("\nopen detail (first {}):", detail.len());
        for line in &detail {
            println!("  {line}");
        }
    }
    if !open_messages.is_empty() {
        println!("\nopen messages (count | catalog | example):");
        let mut rows: Vec<_> = open_messages.iter().collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.1.0));
        for (key, (count, example)) in rows.iter().take(60) {
            println!("  {count:5} | {key} | e.g. {example}");
        }
    }
}

fn sum(map: &BTreeMap<String, usize>) -> usize {
    map.values().sum()
}
