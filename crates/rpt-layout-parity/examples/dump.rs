//! Debug helper: print the normalized layout of a `.rpt` (rpt-rs) or a
//! converted `.rpts`/`.rptz` (rpt-studio runtime).
//! usage: cargo run -p rpt-layout-parity --example dump -- <file> [maxOps]

use rpt_layout_parity::{
    converted_layout, from_studio, import_and_pack, original_layout, studio_layout_from_sealed,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let both = args.iter().any(|arg| arg == "--both");
    let positional: Vec<&String> = args.iter().filter(|arg| !arg.starts_with("--")).collect();
    let path = positional
        .first()
        .expect("usage: dump <file> [maxOps] [--both]");
    let max: usize = positional
        .get(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(200);
    let path = std::path::Path::new(path.as_str());
    let doc = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
    {
        if both {
            let bytes = std::fs::read(path).expect("read");
            let (_, _, sealed) = import_and_pack(&bytes, "report.rpt").expect("import");
            studio_layout_from_sealed(&sealed).expect("layout")
        } else {
            original_layout(path).expect("layout")
        }
    } else {
        converted_layout(path).expect("layout")
    };
    let _ = from_studio;
    println!(
        "page {}x{} mm, {} page(s)",
        doc.page_width_mm,
        doc.page_height_mm,
        doc.pages.len()
    );
    for (index, page) in doc.pages.iter().enumerate() {
        println!(
            "--- page {} ({}x{} mm)",
            index + 1,
            page.width_mm,
            page.height_mm
        );
        for op in page.ops.iter().take(max) {
            match op {
                rpt_layout_parity::LayoutOp::Text {
                    text,
                    x,
                    y,
                    width,
                    height,
                    anchor_x,
                    baseline_y,
                    font_size,
                    bold,
                    font_family,
                    ..
                } => println!(
                    "text ({x:.2},{y:.2} {width:.2}x{height:.2}) anchor=({anchor_x:.2},{baseline_y:.2}) {font_family} {font_size}pt bold={bold} {:?}",
                    text
                ),
                other => println!("{}", serde_json::to_string(other).unwrap_or_default()),
            }
        }
    }
}
