//! rpt-studio expression engine (D014 / WP5, docs/EXPRESSIONS.md).
//!
//! One sandboxed Rhai 1.27 engine (`decimal` feature, no `unchecked`, no file
//! imports, no string `eval`, `set_max_operations(10_000)`, depth 32; looping
//! stays enabled). Ring 2 native functions (calendar, print state, conversion,
//! financial, pattern) are registered here; ring 1 is Rhai itself; ring 3 is
//! `OutOfScope` on the ledger. Importers compile without evaluating (data is
//! absent at import time); the runtime evaluates the compiled script against a
//! [`Cursor`].

use rhai::Engine;
use rust_decimal::Decimal;

pub mod cursor;
pub mod dates;
pub mod fns;

pub use cursor::{Cursor, PrintState, Scope};
pub use dates::{Date, DateTime};

/// JSON value alias (the IR's value domain).
pub type JsonValue = serde_json::Value;

/// Sandbox ceiling (docs/EXPRESSIONS.md): bounded work per evaluation.
const MAX_OPERATIONS: u64 = 10_000;
// Expression/call depth ceiling. Real-world Crystal formulas inline their
// referenced formulas, which can nest statement blocks deeply; 64 is Rhai's own
// default and still bounds the AST well below a stack risk (PR4).
const MAX_DEPTH: usize = 64;

/// Size ceilings (docs/EXPRESSIONS.md sandbox paragraph): native functions and
/// value growth are NOT charged against the operation budget, so without these
/// a script like `loop { s += s; }` would double the string past any operation
/// limit and take the host down. A script that hits a ceiling gets an engine
/// engine error, never a process crash.
pub(crate) const MAX_STRING_SIZE: usize = 1_000_000;
pub(crate) const MAX_ARRAY_SIZE: usize = 100_000;
pub(crate) const MAX_MAP_SIZE: usize = 10_000;

/// One compiled script. Produced at import time (`compile`, never evaluated —
/// data is absent); the runtime evaluates it against a cursor.
#[derive(Debug, Clone)]
pub struct Script {
    pub(crate) ast: rhai::AST,
}

/// The engine holder: one instance per render pass (registration is not free).
pub struct ExprEngine {
    engine: Engine,
}

impl Default for ExprEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ExprEngine {
    /// The sandboxed factory: core+standard Rhai packages, `decimal` feature on
    /// (registered by the crate feature), ring-2 natives, the sandbox ceilings.
    pub fn new() -> Self {
        let mut engine = Engine::new();
        engine.set_max_operations(MAX_OPERATIONS);
        engine.set_max_string_size(MAX_STRING_SIZE);
        engine.set_max_array_size(MAX_ARRAY_SIZE);
        engine.set_max_map_size(MAX_MAP_SIZE);
        engine.set_max_expr_depths(MAX_DEPTH, MAX_DEPTH);
        engine.set_max_call_levels(MAX_DEPTH);
        // No `unchecked` feature, no file imports (default), no string eval of
        // code (the sandbox never registers an eval passthrough). Looping
        // stays enabled: `set_allow_looping(false)` is never used (§4 sink).
        dates::register(&mut engine);
        fns::register(&mut engine);
        cursor::register(&mut engine);
        Self { engine }
    }

    /// Compile without evaluating (import-time mode): the script must be valid
    /// Rhai; data is never touched.
    pub fn compile(&self, source: &str) -> Result<Script, String> {
        self.engine
            .compile(source)
            .map(|ast| Script { ast })
            .map_err(|err| err.to_string())
    }

    /// Evaluate a compiled script against a cursor; the result converts back
    /// to JSON (numbers ride on `Decimal` — f64 is never used on money). The
    /// cursor state (globals/shared maps mutated by the script) is carried
    /// back into the cursor for the next evaluation.
    pub fn eval(&mut self, script: &Script, cursor: &Cursor) -> Result<JsonValue, String> {
        self.engine
            .set_default_tag(rhai::Dynamic::from(cursor.0.clone()));
        let mut scope = rhai::Scope::new();
        let dynamic = self
            .engine
            .eval_ast_with_scope(&mut scope, &script.ast)
            .map_err(|err| err.to_string())?;
        Ok(dynamic_to_json(&dynamic))
    }

    /// Compile + evaluate one source (runtime convenience; importers use
    /// [`ExprEngine::compile`]).
    pub fn eval_source(&mut self, source: &str, cursor: &Cursor) -> Result<JsonValue, String> {
        let script = self.compile(source)?;
        self.eval(&script, cursor)
    }
}

/// One-shot compile for importers. Registration is not free and importers
/// compile hundreds of formulas, so the compile engine is shared per thread
/// (the runtime instead owns one [`ExprEngine`] per render).
pub fn compile(source: &str) -> Result<Script, String> {
    COMPILE_ENGINE.with(|engine| engine.borrow().compile(source))
}

thread_local! {
    static COMPILE_ENGINE: std::cell::RefCell<ExprEngine> =
        std::cell::RefCell::new(ExprEngine::new());
}

// ---------------------------------------------------------------------------
// JSON ⇄ Rhai Dynamic
// ---------------------------------------------------------------------------

/// A JSON number parsed verbatim from its text (arbitrary precision): money
/// never passes through binary64 (§4 sink ban, `loss.numeric.f64`).
pub(crate) fn json_number(text: &str) -> Option<serde_json::Number> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()?
        .as_number()
        .cloned()
}

pub(crate) fn number_to_dynamic(number: &serde_json::Number) -> Dynamic {
    let text = number.to_string();
    if !text.contains(['.', 'e', 'E'])
        && let Ok(int) = text.parse::<i64>()
    {
        return Dynamic::from(int);
    }
    match Decimal::from_str_exact(&text) {
        Ok(decimal) => Dynamic::from(decimal),
        // Exponent notation / values beyond the Decimal domain degrade to f64:
        // never money, never silently (callers surface the value as-is).
        Err(_) => match number.as_f64() {
            Some(f) => Dynamic::from(f),
            None => Dynamic::UNIT,
        },
    }
}

pub(crate) fn json_to_dynamic(value: &serde_json::Value) -> Dynamic {
    json_to_dynamic_ref(value)
}

/// JSON → Rhai value for hosts that feed the cursor (the runtime's totals map):
/// numbers ride on `Decimal` (f64 is never used on money).
pub fn to_dynamic(value: &serde_json::Value) -> Dynamic {
    json_to_dynamic_ref(value)
}

fn json_to_dynamic_ref(value: &serde_json::Value) -> Dynamic {
    match value {
        serde_json::Value::Null => Dynamic::UNIT,
        serde_json::Value::Bool(b) => Dynamic::from(*b),
        serde_json::Value::Number(n) => number_to_dynamic(n),
        serde_json::Value::String(s) => Dynamic::from(s.clone()),
        serde_json::Value::Array(list) => list
            .iter()
            .map(json_to_dynamic)
            .collect::<rhai::Array>()
            .into(),
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone().into(), json_to_dynamic(v)))
            .collect::<rhai::Map>()
            .into(),
    }
}

pub fn dynamic_to_json(dynamic: &Dynamic) -> serde_json::Value {
    if dynamic.is_unit() {
        return serde_json::Value::Null;
    }
    if let Ok(b) = dynamic.as_bool() {
        return serde_json::Value::Bool(b);
    }
    if let Ok(int) = dynamic.as_int() {
        return serde_json::Value::Number(serde_json::Number::from(int));
    }
    if let Some(decimal) = dynamic.clone().try_cast::<Decimal>()
        && let Some(number) = json_number(&decimal.to_string())
    {
        return serde_json::Value::Number(number);
    }
    if let Ok(text) = dynamic.as_immutable_string_ref() {
        return serde_json::Value::String(text.to_string());
    }
    if let Some(date) = dynamic.clone().try_cast::<Date>() {
        return serde_json::Value::String(date.to_string());
    }
    if let Some(datetime) = dynamic.clone().try_cast::<DateTime>() {
        return serde_json::Value::String(datetime.to_string());
    }
    if let Some(time) = dynamic.clone().try_cast::<chrono::NaiveTime>() {
        return serde_json::Value::String(time.format("%H:%M:%S").to_string());
    }
    if let Some(list) = dynamic.clone().try_cast::<rhai::Array>() {
        return serde_json::Value::Array(list.iter().map(dynamic_to_json).collect());
    }
    if let Some(map) = dynamic.clone().try_cast::<rhai::Map>() {
        let mut out = serde_json::Map::new();
        for (key, value) in map {
            out.insert(key.to_string(), dynamic_to_json(&value));
        }
        return serde_json::Value::Object(out);
    }
    // Anything else (functions, odd values): its Rhai display form, verbatim
    // about what the script produced.
    serde_json::Value::String(dynamic.to_string())
}

use rhai::Dynamic;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn eval(source: &str) -> JsonValue {
        let cursor = Cursor::new(&json!({}));
        ExprEngine::new()
            .eval_source(source, &cursor)
            .unwrap_or_else(|e| panic!("compile/eval failed for {source:?}: {e}"))
    }

    #[test]
    fn sandbox_compiles_and_evaluates_basics() {
        assert_eq!(eval("1 + 2"), json!(3));
        assert_eq!(eval("\"a\" + \"b\""), json!("ab"));
        assert_eq!(eval("if 1 < 2 { \"yes\" } else { \"no\" }"), json!("yes"));
    }

    #[test]
    fn while_and_trim_compile_gate() {
        // First-commit gate (EXECUTIVE-PLAN §5 WP5): a Crystal-shaped formula
        // lowered with `while` and `trim` compiles and runs. Rhai's `trim` is
        // a mutating method, so the lowerer emits the mutator block form.
        let script = crate::compile(
            "let s = { let __t = \"  x  \"; __t.trim(); __t }; \
             let i = 0; \
             while i < 2 { i += 1; } \
             s + \":\" + i",
        )
        .expect("While+Trim formula compiles");
        let cursor = Cursor::new(&json!({}));
        let value = ExprEngine::new().eval(&script, &cursor).unwrap();
        assert_eq!(value, json!("x:2"));
    }

    #[test]
    fn money_rides_on_decimal_not_f64() {
        // Fractional literals lower to `parse_decimal` (rhai's default float
        // literals are binary64 — f64 is never used on money).
        let cursor = Cursor::new(&json!({}));
        let mut engine = ExprEngine::new();
        let value = engine
            .eval_source("parse_decimal(\"0.1\") + parse_decimal(\"0.2\")", &cursor)
            .unwrap();
        assert_eq!(value.to_string(), "0.3");
        let value = engine
            .eval_source(
                "parse_decimal(\"19.99\") + parse_decimal(\"0.01\")",
                &cursor,
            )
            .unwrap();
        assert_eq!(value.to_string(), "20.00");
    }

    #[test]
    fn sandbox_rejects_garbage_and_bounds_work() {
        assert!(crate::compile("let = ;").is_err());
        // max_operations bounds runaway loops instead of hanging.
        let cursor = Cursor::new(&json!({}));
        let err = ExprEngine::new()
            .eval_source("let s = 0; loop { s += 1; }", &cursor)
            .unwrap_err();
        assert!(
            err.to_lowercase().contains("operation") || err.to_lowercase().contains("limit"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn sandbox_bounds_value_growth() {
        // Value growth is not charged against the operation budget: without the
        // size ceilings, string doubling would take the host down long before
        // the 10k operation limit. The script gets an engine error.
        let cursor = Cursor::new(&json!({}));
        let err = ExprEngine::new()
            .eval_source("let s = \"x\"; loop { s += s; }", &cursor)
            .unwrap_err();
        assert!(
            err.to_lowercase().contains("string") || err.to_lowercase().contains("size"),
            "unexpected error: {err}"
        );
        let cursor = Cursor::new(&json!({}));
        let err = ExprEngine::new()
            .eval_source("let a = [1]; loop { a += a; }", &cursor)
            .unwrap_err();
        assert!(
            err.to_lowercase().contains("array") || err.to_lowercase().contains("size"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn mutator_aliases_run_as_blocks() {
        assert_eq!(eval("{ let __t = \"  x  \"; __t.trim(); __t }"), json!("x"));
        assert_eq!(eval("to_upper(\"abc\")"), json!("ABC"));
        assert_eq!(eval("to_lower(\"ABC\")"), json!("abc"));
        assert_eq!(eval("len(\"abc\")"), json!(3));
        assert_eq!(eval("sub_string(\"abcdef\", 1, 3)"), json!("bcd"));
    }

    #[test]
    fn format_value_uses_the_shared_formatter() {
        assert_eq!(
            eval("format_value(parse_decimal(\"1234.5\"), \"#,##0.00\")"),
            json!("1,234.50")
        );
        assert_eq!(
            eval("format_value(\"2026-03-07\", \"dd/MM/yyyy\")"),
            json!("07/03/2026")
        );
        assert_eq!(
            eval("format_value(\"2026-03-07\", \"dddd\")"),
            json!("Saturday")
        );
        assert_eq!(eval("format_value(true, \"yesNo\")"), json!("Yes"));
        assert_eq!(
            eval("format_value(parse_decimal(\"-1234.5\"), \"#,##0.00;(#,##0.00)\")"),
            json!("(1,234.50)")
        );
        // The patterned `CStr` alias executes the same formatter.
        assert_eq!(
            eval("c_str(parse_decimal(\"1234.5\"), \"#,##0.00\")"),
            json!("1,234.50")
        );
        // An invalid pattern is a raw fallback, never a panic.
        assert_eq!(eval("format_value(\"x\", \"not a pattern\")"), json!("x"));
    }

    #[test]
    fn cursor_field_path_requires_exact_case() {
        let data = json!({
            "Customer": { "Name": "Ada", "Order Total": 42 },
            "items": [{ "SKU": "A-1", "Qty": 3 }]
        });
        let mut engine = ExprEngine::new();
        let cursor = Cursor::new(&data);
        assert_eq!(
            engine
                .eval_source("field(\"Customer.Name\")", &cursor)
                .unwrap(),
            json!("Ada")
        );
        assert_eq!(
            engine
                .eval_source("field(\"Customer.Order Total\")", &cursor)
                .unwrap(),
            json!(42)
        );
        assert_eq!(
            engine
                .eval_source("field(\"customer.name\")", &cursor)
                .unwrap(),
            json!(null)
        );
        // Loop row fields use the same exact key mapping.
        let row = json!({ "SKU": "A-1", "Qty": 3 });
        let scoped_cursor = Cursor::new(&data);
        scoped_cursor.with_scopes(vec![("item".to_string(), std::rc::Rc::new(row))]);
        assert_eq!(
            engine
                .eval_source("field(\"item.Qty\")", &scoped_cursor)
                .unwrap(),
            json!(3)
        );
        assert_eq!(
            engine
                .eval_source("field(\"item.qty\")", &scoped_cursor)
                .unwrap(),
            json!(null)
        );

        // Case-mismatched paths do not resolve; an exact key wins.
        let variants = json!({ "Customer": { "Name": "Ada" }, "customer": { "Name": "Grace" } });
        let cursor = Cursor::new(&variants);
        assert_eq!(
            engine
                .eval_source("field(\"CUSTOMER.name\")", &cursor)
                .unwrap(),
            json!(null)
        );
        assert_eq!(
            engine
                .eval_source("field(\"customer.Name\")", &cursor)
                .unwrap(),
            json!("Grace")
        );
    }
}
