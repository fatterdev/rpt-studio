//! Lowerers (D014 / WP5, docs/EXPRESSIONS.md): the seven source expression
//! syntaxes → whole Rhai.
//!
//! One shared recursive-descent engine parameterized per dialect (VB/SSRS,
//! Java/JS, token languages), plus the Crystal statement layer (Crystal and
//! Basic syntax). Aggregates inside formulas become `totals[]` records plus a
//! `total("id")` call — never script loops (§4 sink ban). Ring-3 constructs
//! carry a positive identification and stop the lowering (`OutOfScope`);
//! everything else that does not lower keeps the formula `Open` with its source
//! payload. The import **compiles** the lowered script on the engine without
//! evaluating — data is absent at import time.

use rpt_core::{Expr, TotalKind};

pub(crate) mod aggregates;
pub(crate) mod parser;

use parser::Mapped;

/// A lowering failure: the formula stays `Open` with its source payload
/// (never dropped silently), or is identified as ring 3 (`OutOfScope`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LowerError {
    /// Ring-2 hole / unsupported construct: honest Open with a reason.
    Open(String),
    /// Positively identified ring-3 construct: OutOfScope with the closed reason.
    OutOfScope {
        reason: &'static str,
        detail: String,
    },
}

impl LowerError {
    /// The honest ledger message for a lowering failure.
    pub(crate) fn reason_message(&self) -> String {
        match self {
            LowerError::Open(reason) => reason.clone(),
            LowerError::OutOfScope { reason, detail } => format!("{reason}: {detail}"),
        }
    }
}

/// The host the lowering talks to: data-reference mapping and the totals
/// registry (aggregates inside formulas register a `totals[]` entry and get
/// its id back for the `total("id")` call).
pub(crate) trait Host {
    /// Map one source data reference (`{Table.Field}`, `Fields!X.Value`,
    /// `$F{X}`, `row["X"]`, `[Source.Column]`, …) starting at `at` in `src`.
    /// `None` = no reference starts here; the parser falls through to the
    /// primary rules. `Some(Err)` = a reference that does not map → the
    /// formula stays Open (or is positively OutOfScope).
    fn map_ref(&mut self, at: usize, src: &[char]) -> Option<Result<Mapped, LowerError>>;

    /// Register one aggregate found inside the formula: the caller wires it
    /// into `totals[]` and returns the total id the script calls.
    fn register_aggregate(&mut self, kind: TotalKind, field_path: &str, hint: &str) -> String;
}

/// The lowered script of one formula, with the aggregates it consumed.
#[derive(Debug, Clone)]
pub(crate) struct Lowered {
    pub script: String,
}

/// Compile gate (import-time mode): the script must compile on the sandboxed
/// engine without evaluating (data is absent at import time).
pub(crate) fn compiles(script: &str) -> bool {
    rpt_expr::compile(script).is_ok()
}

/// Wrap a lowered script into a `node.data.expr` value (docs/FORMAT.md
/// §Expressions): `{ lang: "rhai", source }`. A script data source carries no
/// fallback `fieldPath` — the caller leaves it empty.
pub(crate) fn expr_binding(script: &str) -> Expr {
    Expr {
        lang: "rhai".to_string(),
        source: script.to_string(),
    }
}
