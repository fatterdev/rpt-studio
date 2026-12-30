//! Layout parity CLI.
//!
//! usage:
//!   rpt-layout-parity <corpus-dir> [--out <dir>] [--filter <substr>] [--limit N] [--threads N]
//!   rpt-layout-parity --report <file.rpt> [--out <dir>]
//!
//! The corpus run writes `layout-parity.json` and `layout-parity.md` under
//! `--out` (default: `layout-parity-report` in the current directory).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use rpt_layout_parity::{
    CompareOptions, CorpusReport, ReportParity, compare, converted_layout, original_layout,
    render_markdown, run_report, summarize,
};

fn usage() -> &'static str {
    "usage: rpt-layout-parity <corpus-dir> [--out <dir>] [--filter <substr>] [--limit N] [--threads N]\n       rpt-layout-parity --report <file.rpt> [--out <dir>]\n       rpt-layout-parity --original <file.rpt> --converted <file.rpts|file.rptz> [--json]"
}

fn main() {
    if let Err(err) = run() {
        eprintln!("rpt-layout-parity: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage());
        return Ok(());
    }
    let mut corpus: Option<PathBuf> = None;
    let mut single: Option<PathBuf> = None;
    let mut original: Option<PathBuf> = None;
    let mut converted: Option<PathBuf> = None;
    let mut json_only = false;
    let mut out_dir = PathBuf::from("layout-parity-report");
    let mut filter: Option<String> = None;
    let mut limit: Option<usize> = None;
    let mut threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let next = |index: usize, name: &str| -> Result<String, String> {
            args.get(index + 1)
                .cloned()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match arg.as_str() {
            "--out" | "-o" => {
                out_dir = PathBuf::from(next(index, arg)?);
                index += 2;
            }
            "--report" | "-r" => {
                single = Some(PathBuf::from(next(index, arg)?));
                index += 2;
            }
            "--original" => {
                original = Some(PathBuf::from(next(index, arg)?));
                index += 2;
            }
            "--converted" => {
                converted = Some(PathBuf::from(next(index, arg)?));
                index += 2;
            }
            "--json" => {
                json_only = true;
                index += 1;
            }
            "--filter" | "-f" => {
                filter = Some(next(index, arg)?);
                index += 2;
            }
            "--limit" | "-n" => {
                limit = Some(
                    next(index, arg)?
                        .parse::<usize>()
                        .map_err(|_| "--limit requires a positive integer".to_string())?,
                );
                index += 2;
            }
            "--threads" | "-j" => {
                threads = next(index, arg)?
                    .parse::<usize>()
                    .map_err(|_| "--threads requires a positive integer".to_string())?
                    .max(1);
                index += 2;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument {other}\n{}", usage()));
            }
            other => {
                if corpus.is_some() {
                    return Err(format!("unexpected extra argument {other}\n{}", usage()));
                }
                corpus = Some(PathBuf::from(other));
                index += 1;
            }
        }
    }

    let options = CompareOptions::default();
    if let (Some(original_path), Some(converted_path)) = (original, converted) {
        let original_doc = original_layout(&original_path)
            .map_err(|err| format!("original {}: {err}", original_path.display()))?;
        let converted_doc = converted_layout(&converted_path)
            .map_err(|err| format!("converted {}: {err}", converted_path.display()))?;
        let comparison = compare(&original_doc, &converted_doc, &options);
        if json_only {
            println!(
                "{}",
                serde_json::to_string(&comparison).map_err(|err| err.to_string())?
            );
        } else {
            println!(
                "score={:.3} precision={:.3} recall={:.3} verdict={} issues={}",
                comparison.score,
                comparison.precision,
                comparison.recall,
                comparison.verdict,
                comparison.issue_count
            );
            for issue in comparison.issues.iter().take(20) {
                println!("  - {}", serde_json::to_string(issue).unwrap_or_default());
            }
        }
        return Ok(());
    }
    if let Some(report_path) = single {
        let result = run_report(&report_path, &options);
        std::fs::create_dir_all(&out_dir)
            .map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;
        let stem = report_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "report".to_string());
        let json_path = out_dir.join(format!("{stem}.layout-parity.json"));
        std::fs::write(
            &json_path,
            serde_json::to_string_pretty(&result).map_err(|err| err.to_string())?,
        )
        .map_err(|err| format!("cannot write {}: {err}", json_path.display()))?;
        println!(
            "{}: {} score={:.3} pages {}/{} issues={}",
            result.file,
            result.verdict,
            result.score,
            result.pages_converted,
            result.pages_original,
            result.issue_count
        );
        for issue in result.issues.iter().take(12) {
            println!("  - {}", serde_json::to_string(issue).unwrap_or_default());
        }
        return Ok(());
    }

    let corpus_dir = corpus.ok_or_else(|| format!("missing corpus directory\n{}", usage()))?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&corpus_dir)
        .map_err(|err| format!("cannot read {}: {err}", corpus_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
        })
        .collect();
    if let Some(filter) = &filter {
        files.retain(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().contains(filter.as_str()))
                .unwrap_or(false)
        });
    }
    files.sort();
    if let Some(limit) = limit {
        files.truncate(limit);
    }
    if files.is_empty() {
        return Err(format!("no .rpt files found in {}", corpus_dir.display()));
    }

    let results = run_parallel(&files, &options, threads);
    let summary = summarize(&results);
    let corpus_report = CorpusReport {
        options,
        summary: summary.clone(),
        reports: results,
    };
    std::fs::create_dir_all(&out_dir)
        .map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;
    let json_path = out_dir.join("layout-parity.json");
    let md_path = out_dir.join("layout-parity.md");
    std::fs::write(
        &json_path,
        serde_json::to_string_pretty(&corpus_report).map_err(|err| err.to_string())?,
    )
    .map_err(|err| format!("cannot write {}: {err}", json_path.display()))?;
    let label = corpus_dir.display().to_string();
    std::fs::write(&md_path, render_markdown(&corpus_report, &label))
        .map_err(|err| format!("cannot write {}: {err}", md_path.display()))?;
    println!(
        "{} reports: {} ok, {} failed | verdicts: {} parity, {} better, {} close, {} divergent | mean score {:.3}",
        summary.total,
        summary.ok,
        summary.failed,
        summary.parity,
        summary.better,
        summary.close,
        summary.divergent,
        summary.mean_score
    );
    println!("wrote {} and {}", json_path.display(), md_path.display());
    Ok(())
}

fn run_parallel(files: &[PathBuf], options: &CompareOptions, threads: usize) -> Vec<ReportParity> {
    let next = AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Vec<(usize, ReportParity)>>> = (0..threads)
        .map(|_| std::sync::Mutex::new(Vec::new()))
        .collect();
    std::thread::scope(|scope| {
        for slot in &slots {
            scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= files.len() {
                        break;
                    }
                    local.push((index, run_report(&files[index], options)));
                }
                *slot.lock().expect("slot mutex") = local;
            });
        }
    });
    let mut all: Vec<(usize, ReportParity)> = slots
        .into_iter()
        .flat_map(|slot| slot.into_inner().expect("slot mutex"))
        .collect();
    all.sort_by_key(|(index, _)| *index);
    all.into_iter().map(|(_, report)| report).collect()
}

#[allow(dead_code)]
fn _path_display(path: &Path) -> String {
    path.display().to_string()
}
