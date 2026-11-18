//! Aggregate-name mapping (docs/EXPRESSIONS.md §2.3): the aggregate families
//! of all seven source languages map onto the fixed WP4 kind list; the formula
//! becomes a `totals[]` record plus a `total("id")` call. `Count` keeps its
//! Open row (value-count semantics, WP4 decision).

use rpt_core::TotalKind;

/// The aggregate operations of the fixed WP4 kind list, with every source
/// spelling (Crystal summaries, SSRS aggregates, Jasper variables, BIRT
/// `Total.*`, token `Sum`, .NET/DevExpress criteria).
pub(crate) fn aggregate_kind(name: &str) -> Option<TotalKind> {
    let kind = match name.to_ascii_lowercase().as_str() {
        "sum" | "totalsum" => TotalKind::Sum,
        "avg" | "average" | "totalavg" | "totalaverage" => TotalKind::Avg,
        "min" | "minimum" | "lowest" | "totalmin" => TotalKind::Min,
        "max" | "maximum" | "highest" | "totalmax" => TotalKind::Max,
        "countdistinct" | "distinctcount" | "totalcountdistinct" => TotalKind::CountDistinct,
        "stdev" | "samplestandarddeviation" | "totalstandarddeviation" => TotalKind::StDev,
        "stdevp" | "popstandarddeviation" => TotalKind::StDevP,
        "var" | "samplevariance" | "totalvariance" => TotalKind::Var,
        "varp" | "popvariance" => TotalKind::VarP,
        "runningvalue" | "runningsum" | "totalrunningsum" => TotalKind::RunningValue,
        "rownumber" | "row_number" => TotalKind::RowNumber,
        _ => return None,
    };
    Some(kind)
}

/// `Count` semantics (docs/LOSS-MAP.md, WP4): Crystal/SSRS/BIRT `Count` counts
/// **non-null values**; the IR `count` counts rows. A silently dropped value
/// filter would be a fake match — the formula stays Open.
pub(crate) const COUNT_VALUE_SEMANTICS: &str = "Count counts non-null values; the IR count counts rows (WP4 decision) — the formula stays Open";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_map_to_the_fixed_kind_list() {
        assert_eq!(aggregate_kind("Sum"), Some(TotalKind::Sum));
        assert_eq!(aggregate_kind("Average"), Some(TotalKind::Avg));
        assert_eq!(
            aggregate_kind("DistinctCount"),
            Some(TotalKind::CountDistinct)
        );
        assert_eq!(
            aggregate_kind("SampleStandardDeviation"),
            Some(TotalKind::StDev)
        );
        assert_eq!(aggregate_kind("PopVariance"), Some(TotalKind::VarP));
        assert_eq!(aggregate_kind("runningSum"), Some(TotalKind::RunningValue));
        assert_eq!(aggregate_kind("RowNumber"), Some(TotalKind::RowNumber));
        assert_eq!(aggregate_kind("Total.max"), None);
        assert_eq!(aggregate_kind("Count"), None);
    }
}
