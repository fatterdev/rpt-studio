//! The evaluation cursor (docs/EXPRESSIONS.md §2): the per-eval state the
//! runtime passes to compiled scripts — data root, loop scopes, print state,
//! resolved totals, and the Global/Shared variable maps.
//!
//! The cursor rides the engine's custom-state tag (`Engine::set_default_tag` +
//! `NativeCallContext::tag()`): registered functions read it from the calling
//! context, scripts call it bare (`field("X")`, `total("id")`, …). State is
//! owned (`Rc`) so the cursor type stays `'static` and registrable; the runtime
//! clones the data root once per render and shares it.

use std::cell::RefCell;
use std::rc::Rc;

use rhai::{Dynamic, NativeCallContext};

use crate::{JsonValue, json_to_dynamic};

/// One open repeat iteration: the loop alias bound to the current row
/// (same shape as `rpt_runtime_core::eval::Scope`).
pub type Scope = (String, Rc<JsonValue>);

/// Print state the host supplies (docs/RUNTIME.md): absent values render as no
/// value — the runtime never invents a timestamp (PDF byte-determinism).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrintState {
    pub page_number: Option<u64>,
    pub total_pages: Option<u64>,
    pub record_number: Option<u64>,
    pub group_number: Option<u64>,
    pub first_record: Option<bool>,
    pub last_record: Option<bool>,
    /// The previous/next row of the row source (Previous/Next aliases).
    pub previous_row: Option<Rc<JsonValue>>,
    pub next_row: Option<Rc<JsonValue>>,
    /// ISO date/time strings and document properties.
    pub print_date: Option<String>,
    pub print_time: Option<String>,
    pub modification_date: Option<String>,
    pub modification_time: Option<String>,
    pub data_date: Option<String>,
    pub data_time: Option<String>,
    pub report_title: Option<String>,
    pub report_comments: Option<String>,
    pub file_author: Option<String>,
    pub file_path: Option<String>,
    pub file_creation_date: Option<String>,
    pub record_selection_formula: Option<String>,
    pub group_selection_formula: Option<String>,
}

/// The mutable per-eval state behind a [`Cursor`].
#[derive(Debug, Default, Clone)]
pub(crate) struct Core {
    pub data: Rc<JsonValue>,
    pub scopes: Vec<Scope>,
    pub print: PrintState,
    /// Resolved totals keyed by total id (the runtime fills this per eval from
    /// the `TotalEngine`; an unresolvable bucket is simply absent → `total()`
    /// returns no value).
    pub totals: rhai::Map,
    pub globals: rhai::Map,
    pub shared: rhai::Map,
    /// Resolved first-class variables (D018 / CE3, docs/FORMAT.md §Variables)
    /// keyed by variable id — the current instance values of the placement.
    pub variables: rhai::Map,
    /// The variable ids the last evaluation asked for (dependency discovery).
    pub variable_requests: Vec<String>,
}

/// A cloneable handle over the evaluation state (`Rc<RefCell<Core>>`): one
/// instance per render, updated between evaluations.
#[derive(Debug, Clone, Default)]
pub struct Cursor(pub(crate) Rc<RefCell<Core>>);

impl Cursor {
    /// A cursor over the data root. The root is cloned once (shared by every
    /// evaluation of this render through the `Rc`).
    pub fn new(data: &JsonValue) -> Self {
        Self(Rc::new(RefCell::new(Core {
            data: Rc::new(data.clone()),
            ..Core::default()
        })))
    }

    /// Replace the loop scopes for the next evaluation (innermost last).
    pub fn with_scopes(&self, scopes: Vec<Scope>) -> &Self {
        self.0.borrow_mut().scopes = scopes;
        self
    }

    pub fn with_print(&self, print: PrintState) -> &Self {
        self.0.borrow_mut().print = print;
        self
    }

    /// Fill the resolved-total map for the next evaluation.
    pub fn with_totals(&self, totals: rhai::Map) -> &Self {
        self.0.borrow_mut().totals = totals;
        self
    }

    /// Fill the resolved first-class variables for the next evaluation
    /// (D018 / CE3): `variable("id")` reads this map.
    pub fn with_variables(&self, variables: rhai::Map) -> &Self {
        self.0.borrow_mut().variables = variables;
        self
    }

    /// The variable ids the last evaluation requested (dependency discovery).
    pub fn take_variable_requests(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().variable_requests)
    }

    /// The Global/Shared variable maps carried across evaluations of one
    /// render (Crystal Global/Shared variables — three maps, one mechanism;
    /// Local variables live in the script itself).
    pub fn state(&self) -> (rhai::Map, rhai::Map) {
        let core = self.0.borrow();
        (core.globals.clone(), core.shared.clone())
    }

    pub fn set_state(&self, globals: rhai::Map, shared: rhai::Map) -> &Self {
        let mut core = self.0.borrow_mut();
        core.globals = globals;
        core.shared = shared;
        self
    }
}

/// Resolve a dotted path to a script value against the innermost loop alias
/// first, then the data root (`docs/FORMAT.md` evaluation semantics - same
/// contract as the runtime).
pub(crate) fn resolve_dynamic(path: &str, scopes: &[Scope], root: &JsonValue) -> Dynamic {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Dynamic::UNIT;
    }
    for (alias, row) in scopes.iter().rev() {
        if *alias == segments[0] {
            if let Some(resolved) = walk(row, &segments[1..]) {
                return json_to_dynamic(resolved);
            }
            // The alias matched but the remainder does not exist in the row:
            // the path belongs to the loop scope, do not fall through.
            return Dynamic::UNIT;
        }
    }
    match walk(root, &segments) {
        Some(resolved) => json_to_dynamic(resolved),
        None => Dynamic::UNIT,
    }
}

fn walk<'v>(value: &'v JsonValue, segments: &[&str]) -> Option<&'v JsonValue> {
    let mut current = value;
    for segment in segments {
        current = match current {
            JsonValue::Object(map) => map.get(*segment)?,
            JsonValue::Array(list) => {
                if let Ok(index) = segment.parse::<usize>() {
                    list.get(index)?
                } else {
                    // D022: a non-numeric segment on an array selects element 0
                    // and applies the segment as an object key (Crystal-style
                    // page-header fields read the first row of a collection).
                    match list.first()? {
                        JsonValue::Object(map) => map.get(*segment)?,
                        _ => return None,
                    }
                }
            }
            _ => return None,
        };
    }
    Some(current)
}

/// Resolve a path against one row (Previous/Next aliases): alias-head aware
/// against the current scopes, then the bare row, then no value.
fn resolve_on_row(path: &str, row: Option<&JsonValue>, scopes: &[Scope]) -> Dynamic {
    let Some(row) = row else {
        return Dynamic::UNIT;
    };
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Dynamic::UNIT;
    }
    for (alias, _) in scopes.iter().rev() {
        if *alias == segments[0] {
            if let Some(resolved) = walk(row, &segments[1..]) {
                return json_to_dynamic(resolved);
            }
            return Dynamic::UNIT;
        }
    }
    match walk(row, &segments) {
        Some(resolved) => json_to_dynamic(resolved),
        None => Dynamic::UNIT,
    }
}

pub(crate) fn register(engine: &mut rhai::Engine) {
    // Data references (docs/EXPRESSIONS.md §2.5): every source syntax lowers
    // to field/param on the cursor.
    engine.register_fn("field", |ctx: NativeCallContext, path: &str| -> Dynamic {
        let Some(state) = core_of(&ctx) else {
            return Dynamic::UNIT;
        };
        let core = state.borrow();
        resolve_dynamic(path, &core.scopes, &core.data)
    });
    engine.register_fn("param", |ctx: NativeCallContext, name: &str| -> Dynamic {
        let Some(state) = core_of(&ctx) else {
            return Dynamic::UNIT;
        };
        let core = state.borrow();
        resolve_dynamic(&format!("?{name}"), &core.scopes, &core.data)
    });
    // Aggregates (docs/EXPRESSIONS.md §2.3): a `totals[]` call, never a loop.
    engine.register_fn("total", |ctx: NativeCallContext, id: &str| -> Dynamic {
        let Some(state) = core_of(&ctx) else {
            return Dynamic::UNIT;
        };
        let core = state.borrow();
        core.totals.get(id).cloned().unwrap_or(Dynamic::UNIT)
    });
    // First-class variables (D018 / CE3, docs/FORMAT.md §Variables): a usage is
    // an engine call by id — the definition stays the single evaluation point.
    // A request for a value that is not resolved yet is recorded so the runtime
    // can evaluate the dependency and re-run the script.
    engine.register_fn("variable", |ctx: NativeCallContext, id: &str| -> Dynamic {
        let Some(state) = core_of(&ctx) else {
            return Dynamic::UNIT;
        };
        let mut core = state.borrow_mut();
        core.variable_requests.push(id.to_string());
        core.variables.get(id).cloned().unwrap_or(Dynamic::UNIT)
    });

    // Print state (docs/EXPRESSIONS.md §2.2).
    engine.register_fn("page_number", |ctx: NativeCallContext| -> Dynamic {
        with_print(&ctx, |p| match p.page_number {
            Some(n) => Dynamic::from(n as i64),
            None => Dynamic::UNIT,
        })
    });
    engine.register_fn("total_pages", |ctx: NativeCallContext| -> Dynamic {
        with_print(&ctx, |p| match p.total_pages {
            Some(n) => Dynamic::from(n as i64),
            None => Dynamic::UNIT,
        })
    });
    engine.register_fn("record_number", |ctx: NativeCallContext| -> Dynamic {
        with_print(&ctx, |p| match p.record_number {
            Some(n) => Dynamic::from(n as i64),
            None => Dynamic::UNIT,
        })
    });
    engine.register_fn("group_number", |ctx: NativeCallContext| -> Dynamic {
        with_print(&ctx, |p| match p.group_number {
            Some(n) => Dynamic::from(n as i64),
            None => Dynamic::UNIT,
        })
    });
    engine.register_fn("on_first_record", |ctx: NativeCallContext| -> bool {
        with_print(&ctx, |p| p.first_record.unwrap_or(false))
    });
    engine.register_fn("on_last_record", |ctx: NativeCallContext| -> bool {
        with_print(&ctx, |p| p.last_record.unwrap_or(false))
    });
    engine.register_fn(
        "previous",
        |ctx: NativeCallContext, path: &str| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return Dynamic::UNIT;
            };
            let core = state.borrow();
            resolve_on_row(path, core.print.previous_row.as_deref(), &core.scopes)
        },
    );
    engine.register_fn("next", |ctx: NativeCallContext, path: &str| -> Dynamic {
        let Some(state) = core_of(&ctx) else {
            return Dynamic::UNIT;
        };
        let core = state.borrow();
        resolve_on_row(path, core.print.next_row.as_deref(), &core.scopes)
    });
    for (name, pick) in PRINT_PICKS {
        engine.register_fn(name, move |ctx: NativeCallContext| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return Dynamic::UNIT;
            };
            let core = state.borrow();
            match (pick)(&core.print) {
                Some(text) => Dynamic::from(text.to_string()),
                None => Dynamic::UNIT,
            }
        });
    }

    // Global/Shared variable maps (Crystal GlobalVar/SharedVar; Local is `let`).
    engine.register_fn(
        "global_var",
        |ctx: NativeCallContext, name: &str, value: Dynamic| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return value;
            };
            state
                .borrow_mut()
                .globals
                .insert(name.into(), value.clone());
            value
        },
    );
    engine.register_fn(
        "shared_var",
        |ctx: NativeCallContext, name: &str, value: Dynamic| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return value;
            };
            state.borrow_mut().shared.insert(name.into(), value.clone());
            value
        },
    );
    engine.register_fn(
        "global_get",
        |ctx: NativeCallContext, name: &str| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return Dynamic::UNIT;
            };
            state
                .borrow()
                .globals
                .get(name)
                .cloned()
                .unwrap_or(Dynamic::UNIT)
        },
    );
    engine.register_fn(
        "shared_get",
        |ctx: NativeCallContext, name: &str| -> Dynamic {
            let Some(state) = core_of(&ctx) else {
                return Dynamic::UNIT;
            };
            state
                .borrow()
                .shared
                .get(name)
                .cloned()
                .unwrap_or(Dynamic::UNIT)
        },
    );
}

type PrintPick = fn(&PrintState) -> Option<&String>;

const PRINT_PICKS: [(&str, PrintPick); 13] = [
    ("print_date", |p| p.print_date.as_ref()),
    ("print_time", |p| p.print_time.as_ref()),
    ("modification_date", |p| p.modification_date.as_ref()),
    ("modification_time", |p| p.modification_time.as_ref()),
    ("data_date", |p| p.data_date.as_ref()),
    ("data_time", |p| p.data_time.as_ref()),
    ("report_title", |p| p.report_title.as_ref()),
    ("report_comments", |p| p.report_comments.as_ref()),
    ("file_author", |p| p.file_author.as_ref()),
    ("file_path", |p| p.file_path.as_ref()),
    ("file_creation_date", |p| p.file_creation_date.as_ref()),
    ("record_selection_formula", |p| {
        p.record_selection_formula.as_ref()
    }),
    ("group_selection_formula", |p| {
        p.group_selection_formula.as_ref()
    }),
];

fn with_print<R>(ctx: &NativeCallContext, pick: impl FnOnce(&PrintState) -> R) -> R {
    let Some(core) = core_of(ctx) else {
        let empty = PrintState::default();
        return pick(&empty);
    };
    let guard = core.borrow();
    pick(&guard.print)
}

fn core_of(ctx: &NativeCallContext) -> Option<Rc<RefCell<Core>>> {
    ctx.tag()?.clone().try_cast::<Rc<RefCell<Core>>>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExprEngine;
    use serde_json::json;

    #[test]
    fn field_path_reads_first_row_for_root_array_and_numeric_segments() {
        let data = json!({
            "root": [{ "col": "AB123" }, { "col": "CD456" }],
            "items": [{ "sku": "A" }, { "sku": "B" }],
            "empty": []
        });
        let mut engine = ExprEngine::new();
        let cursor = Cursor::new(&data);
        assert_eq!(
            engine.eval_source("field(\"root.col\")", &cursor).unwrap(),
            json!("AB123")
        );
        assert_eq!(
            engine.eval_source("field(\"ROOT.COL\")", &cursor).unwrap(),
            json!(null)
        );
        assert_eq!(
            engine
                .eval_source("field(\"items.1.sku\")", &cursor)
                .unwrap(),
            json!("B")
        );
        assert_eq!(
            engine.eval_source("field(\"empty.col\")", &cursor).unwrap(),
            json!(null)
        );
    }

    #[test]
    fn scope_aliases_match_exactly_and_case_mismatches_resolve_nothing() {
        let data = json!({ "line": { "sku": "root" } });
        let mut engine = ExprEngine::new();

        let row = Rc::new(json!({ "sku": "ROW" }));
        let cursor = Cursor::new(&data);
        cursor.with_scopes(vec![("LineItem".to_string(), row)]);
        assert_eq!(
            engine
                .eval_source("field(\"LineItem.sku\")", &cursor)
                .unwrap(),
            json!("ROW")
        );
        // Case-mismatched alias head falls through to the root (which has no
        // such key here): no value.
        assert_eq!(
            engine
                .eval_source("field(\"lineitem.sku\")", &cursor)
                .unwrap(),
            json!(null)
        );
        // Alias matched but remainder missing: no root fallthrough.
        assert_eq!(
            engine
                .eval_source("field(\"LineItem.missing\")", &cursor)
                .unwrap(),
            json!(null)
        );

        // Exact heads pick their own scope; a case-mismatched head resolves
        // nothing (no case-insensitive alias fallback).
        let row_a = Rc::new(json!({ "sku": "A" }));
        let row_b = Rc::new(json!({ "sku": "B" }));
        let scoped = Cursor::new(&data);
        scoped.with_scopes(vec![
            ("line".to_string(), row_a),
            ("LINE".to_string(), row_b),
        ]);
        assert_eq!(
            engine.eval_source("field(\"Line.sku\")", &scoped).unwrap(),
            json!(null)
        );
        assert_eq!(
            engine.eval_source("field(\"line.sku\")", &scoped).unwrap(),
            json!("A")
        );
        assert_eq!(
            engine.eval_source("field(\"LINE.sku\")", &scoped).unwrap(),
            json!("B")
        );

        // previous()/next() row paths follow the same exact scope-head rule.
        let print = PrintState {
            previous_row: Some(Rc::new(json!({ "sku": "PREV" }))),
            ..PrintState::default()
        };
        let prev_cursor = Cursor::new(&data);
        prev_cursor
            .with_scopes(vec![(
                "LineItem".to_string(),
                Rc::new(json!({ "sku": "ROW" })),
            )])
            .with_print(print);
        assert_eq!(
            engine
                .eval_source("previous(\"LineItem.sku\")", &prev_cursor)
                .unwrap(),
            json!("PREV")
        );
        assert_eq!(
            engine
                .eval_source("previous(\"lineitem.sku\")", &prev_cursor)
                .unwrap(),
            json!(null)
        );
    }
}
