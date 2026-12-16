//! Shared recursive-descent lowering engine (docs/EXPRESSIONS.md): the seven
//! source expression syntaxes lower onto whole Rhai — ring 1 (stdlib) through
//! operator/statement translation, ring 2 through the alias tables, ring 3
//! through positive identifications (`OutOfScope`). Anything that does not
//! lower keeps the formula `Open` with its source payload.

use rpt_core::TotalKind;

use crate::expr::Host;
use crate::expr::LowerError;
use crate::expr::aggregates::{COUNT_VALUE_SEMANTICS, aggregate_kind};

/// Dialect knobs for the shared engine.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Dialect {
    /// Keyword operators: source word → Rhai (`Mod`, `And`/`AndAlso`, …).
    pub keywords: &'static [(&'static str, &'static str)],
    /// `^` is the power operator (Crystal/VB/token languages); JS uses `**`.
    pub caret_power: bool,
    /// `&` concatenates strings (VB/Basic).
    pub amp_concat: bool,
    /// `?:` ternary (Java/JS).
    pub ternary: bool,
    /// `#2024-01-15#` date literals (Basic).
    pub hash_dates: bool,
    /// `.member()` postfix calls (Java/JS; token languages use them to spot
    /// custom .NET methods).
    pub member_calls: bool,
    /// Statement layer (Crystal/Basic): If/While/For/Select/declarations.
    pub statements: bool,
    /// Basic syntax specifics (`Dim x As T`, `End If` mandatory, `=` assignment).
    pub basic: bool,
    /// 1-based string indices (Crystal/VB/token languages); Java/JS keep 0-based.
    pub one_based_strings: bool,
    /// Token dialect (FRX/MRT/REPX): unknown member calls are custom .NET
    /// methods → `foreignRuntime`, not a ring-2 hole.
    pub token_dotnet: bool,
}

/// Keyword operators of the VB/SSRS dialect.
pub(crate) const VB_KEYWORDS: &[(&str, &str)] = &[
    ("Mod", "%"),
    ("AndAlso", "&&"),
    ("And", "&&"),
    ("OrElse", "||"),
    ("Or", "||"),
    ("Not", "!"),
];

/// Lower one source **expression** (VB/SSRS, Java/JS, token languages) to Rhai.
pub(crate) fn lower_expression(
    source: &str,
    dialect: Dialect,
    host: &mut dyn Host,
) -> Result<String, LowerError> {
    let mut p = P::new(source, dialect, host);
    let expr = p.parse_expr()?;
    p.skip_trivia();
    if p.pos < p.src.len() {
        return Err(LowerError::Open(format!(
            "unconsumed input after the expression: {:?}",
            p.rest_prefix()
        )));
    }
    Ok(expr)
}

/// Lower one Crystal formula (Crystal or Basic syntax): the statement layer
/// wraps the expression engine.
pub(crate) fn lower_crystal(
    source: &str,
    basic: bool,
    host: &mut dyn Host,
) -> Result<String, LowerError> {
    let dialect = Dialect {
        keywords: VB_KEYWORDS,
        caret_power: true,
        // Crystal and Basic both concatenate strings with `&`.
        amp_concat: true,
        ternary: false,
        hash_dates: basic,
        member_calls: false,
        statements: true,
        basic,
        one_based_strings: true,
        token_dotnet: false,
    };
    let mut p = P::new(source, dialect, host);
    let mut out = String::new();
    p.parse_statements(&mut out, &mut Vars::default(), &[])?;
    // The statement layer terminates every statement with `;`. The formula's
    // value is its last statement, so drop the final separator: the script
    // stays a valid standalone expression and can be inlined as a block.
    while out.ends_with(';') || out.ends_with(char::is_whitespace) {
        out.pop();
    }
    Ok(out)
}

/// Tracked variable scopes of one formula (three maps, one mechanism —
/// Local lives in the script, Global/Shared in the cursor maps).
#[derive(Default)]
struct Vars {
    locals: Vec<String>,
    globals: Vec<String>,
    shared: Vec<String>,
}

impl Vars {
    fn track(&self, name: &str) -> Track {
        if self.globals.iter().any(|g| g == name) {
            Track::Global
        } else if self.shared.iter().any(|g| g == name) {
            Track::Shared
        } else {
            Track::Local
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Track {
    Local,
    Global,
    Shared,
}

struct P<'h> {
    src: Vec<char>,
    pos: usize,
    dialect: Dialect,
    host: &'h mut dyn Host,
}

impl<'h> P<'h> {
    fn new(source: &str, dialect: Dialect, host: &'h mut dyn Host) -> Self {
        Self {
            src: source.chars().collect(),
            pos: 0,
            dialect,
            host,
        }
    }

    fn rest_prefix(&self) -> String {
        self.src[self.pos.min(self.src.len())..]
            .iter()
            .take(40)
            .collect()
    }

    fn peek(&self) -> Option<char> {
        self.src.get(self.pos).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.src.get(self.pos + ahead).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        for (offset, expected) in text.chars().enumerate() {
            if self.peek_at(offset) != Some(expected) {
                return false;
            }
        }
        true
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.starts_with(text) {
            self.pos += text.chars().count();
            true
        } else {
            false
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                self.pos += 1;
            }
            if self.starts_with("//") {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.pos += 1;
                }
                continue;
            }
            if self.starts_with("/*") {
                self.pos += 2;
                while self.peek().is_some() && !self.starts_with("*/") {
                    self.pos += 1;
                }
                self.eat("*/");
                continue;
            }
            if self.dialect.basic && self.peek() == Some('\'') {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    /// Scan the next identifier (word) without consuming it.
    fn peek_ident(&self) -> Option<String> {
        let mut offset = 0;
        while matches!(self.peek_at(offset), Some(c) if c.is_whitespace()) {
            offset += 1;
        }
        if !self
            .peek_at(offset)
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            return None;
        }
        let start = offset;
        while self
            .peek_at(offset)
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            offset += 1;
        }
        Some(
            self.src[self.pos + start..self.pos + offset]
                .iter()
                .collect(),
        )
    }

    fn ident(&mut self) -> Option<String> {
        let word = self.peek_ident()?;
        self.pos += self.peek_ident_whitespace();
        self.pos += word.chars().count();
        Some(word)
    }

    fn peek_ident_whitespace(&self) -> usize {
        let mut offset = 0;
        while matches!(self.peek_at(offset), Some(c) if c.is_whitespace()) {
            offset += 1;
        }
        offset
    }

    /// Consume `word` as a keyword (case-insensitive) when it is next.
    fn eat_keyword(&mut self, word: &str) -> bool {
        match self.peek_ident() {
            Some(ident) if ident.eq_ignore_ascii_case(word) => {
                self.pos += self.peek_ident_whitespace();
                self.pos += ident.chars().count();
                true
            }
            _ => false,
        }
    }

    /// The Rhai operator the next keyword maps to (without consuming).
    fn peek_keyword_op(&self) -> Option<&'static str> {
        let ident = self.peek_ident()?;
        self.dialect
            .keywords
            .iter()
            .find(|(word, _)| ident.eq_ignore_ascii_case(word))
            .map(|(_, rhai)| *rhai)
    }

    fn eat_keyword_op(&mut self, rhai_op: &str) -> bool {
        match self.peek_keyword_op() {
            Some(op) if op == rhai_op => {
                self.pos += self.peek_ident_whitespace();
                self.pos += self.peek_ident().unwrap_or_default().chars().count();
                true
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    fn parse_expr(&mut self) -> Result<String, LowerError> {
        if self.dialect.ternary {
            self.parse_ternary()
        } else {
            self.parse_or()
        }
    }

    fn parse_ternary(&mut self) -> Result<String, LowerError> {
        let cond = self.parse_or()?;
        self.skip_trivia();
        if self.eat("?") {
            let then = self.parse_ternary()?;
            self.skip_trivia();
            if !self.eat(":") {
                return Err(LowerError::Open("ternary without ':'".to_string()));
            }
            let alt = self.parse_ternary()?;
            Ok(format!("if ({cond}) {{ {then} }} else {{ {alt} }}"))
        } else {
            Ok(cond)
        }
    }

    fn parse_or(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_and()?;
        loop {
            self.skip_trivia();
            if self.eat("||") || self.eat_keyword_op("||") {
                let right = self.parse_and()?;
                left = format!("({left}) || ({right})");
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_and(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_not()?;
        loop {
            self.skip_trivia();
            if self.eat("&&") || self.eat_keyword_op("&&") {
                let right = self.parse_not()?;
                left = format!("({left}) && ({right})");
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_not(&mut self) -> Result<String, LowerError> {
        self.skip_trivia();
        if self.eat("!") || self.eat_keyword_op("!") {
            let inner = self.parse_not()?;
            return Ok(format!("!({inner})"));
        }
        self.parse_cmp()
    }

    fn parse_cmp(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_add()?;
        loop {
            self.skip_trivia();
            let op = if self.starts_with("==") {
                Some("==")
            } else if self.starts_with("!=") || self.starts_with("<>") {
                Some("!=")
            } else if self.starts_with("<=") {
                Some("<=")
            } else if self.starts_with(">=") {
                Some(">=")
            } else if self.starts_with("=") {
                // Crystal/VB `=` compares in expression position (assignments
                // are statements, handled before expressions are parsed).
                Some("==")
            } else if self.starts_with("<") {
                Some("<")
            } else if self.starts_with(">") {
                Some(">")
            } else {
                None
            };
            let Some(op) = op else {
                // Crystal pattern operator / criteria `Like`.
                if self.eat_keyword("like") {
                    let right = self.parse_add()?;
                    left = format!("like_match({left}, {right})");
                    continue;
                }
                return Ok(left);
            };
            self.pos += match op {
                "==" if self.starts_with("==") => 2,
                "!=" => 2, // `!=` or `<>`
                "<=" | ">=" => 2,
                _ => 1, // `=`, `<`, `>`
            };
            let right = self.parse_add()?;
            left = format!("({left}) {op} ({right})");
        }
    }

    fn parse_add(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_mul()?;
        loop {
            self.skip_trivia();
            if self.eat("+") {
                let right = self.parse_mul()?;
                left = format!("({left}) + ({right})");
            } else if self.eat("-") {
                let right = self.parse_mul()?;
                left = format!("({left}) - ({right})");
            } else if self.dialect.amp_concat
                && self.peek() == Some('&')
                && self.peek_at(1) != Some('&')
            {
                self.pos += 1;
                let right = self.parse_mul()?;
                left = format!("({left}) + ({right})");
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_mul(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_pow()?;
        loop {
            self.skip_trivia();
            let op = if self.starts_with("**") {
                None
            } else if self.starts_with("*") {
                Some("*")
            } else if self.starts_with("/") {
                Some("/")
            } else if self.starts_with("%") {
                Some("%")
            } else {
                None
            };
            let Some(op) = op else {
                if self.eat("\\") {
                    // Crystal integer division: Rhai's `/` on integers is
                    // integer division; the operand kinds decide (decimal
                    // operands stay decimal, as the source type does).
                    let right = self.parse_pow()?;
                    left = format!("({left}) / ({right})");
                    continue;
                }
                if self.eat_keyword_op("%") {
                    let right = self.parse_pow()?;
                    left = format!("({left}) % ({right})");
                    continue;
                }
                return Ok(left);
            };
            self.pos += 1;
            let right = self.parse_pow()?;
            left = format!("({left}) {op} ({right})");
        }
    }

    fn parse_pow(&mut self) -> Result<String, LowerError> {
        let mut left = self.parse_unary()?;
        loop {
            self.skip_trivia();
            if (self.dialect.caret_power && self.peek() == Some('^')) || self.eat("**") {
                if self.peek() == Some('^') {
                    self.pos += 1;
                }
                let right = self.parse_unary()?;
                left = format!("({left}) ** ({right})");
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_unary(&mut self) -> Result<String, LowerError> {
        self.skip_trivia();
        if self.peek() == Some('-') {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Ok(format!("-({inner})"));
        }
        if self.peek() == Some('+') {
            self.pos += 1;
            return self.parse_unary();
        }
        if self.eat("!") || self.eat_keyword_op("!") {
            let inner = self.parse_unary()?;
            return Ok(format!("!({inner})"));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<String, LowerError> {
        let mut value = self.parse_primary()?;
        loop {
            self.skip_trivia();
            if !self.dialect.member_calls || self.peek() != Some('.') {
                return Ok(value);
            }
            // Member chain: alias it, spot the qualified class call (≥2 dots
            // with no aliased member → Java/Groovy class call), or (token
            // dialects) the custom .NET method.
            let segments = self.scan_member_chain()?;
            let is_call = segments.call;
            // BCL `Math` is ring 2 (docs/EXPRESSIONS.md §2.4): `Math.X(...)`
            // and `System.Math.X(...)` lower onto the engine, before the
            // qualified-class-call check would mark the namespace foreign.
            let math_pair = (segments.names.len() == 2
                && segments.names[0].eq_ignore_ascii_case("math"))
                || (segments.names.len() == 1 && value.eq_ignore_ascii_case("Math"));
            if is_call && math_pair {
                let member = segments.names.last().expect("non-empty chain").clone();
                let args = self.call_args()?;
                value = math_call(&member, &args)?;
                continue;
            }
            if is_call
                && segments.names.len() >= 2
                && !segments
                    .names
                    .iter()
                    .any(|n| member_alias(n).is_some() || n == "value")
            {
                return Err(LowerError::OutOfScope {
                    reason: crate::out_of_scope::FOREIGN_RUNTIME,
                    detail: format!(
                        "qualified class call '{}' beyond the aliases",
                        segments.names.join(".")
                    ),
                });
            }
            for (position, member) in segments.names.iter().enumerate() {
                let last = position + 1 == segments.names.len();
                let member_lower = member.to_ascii_lowercase();
                let Some(alias) = member_alias(&member_lower) else {
                    if self.dialect.token_dotnet {
                        return Err(LowerError::OutOfScope {
                            reason: crate::out_of_scope::FOREIGN_RUNTIME,
                            detail: format!("custom .NET method '{member}'"),
                        });
                    }
                    return Err(LowerError::Open(format!(
                        "member call '{member}' has no alias yet"
                    )));
                };
                let take_args = last && is_call;
                match alias {
                    MemberAlias::ToUpper => {
                        if take_args {
                            self.call_args()?;
                        }
                        value = format!("to_upper({value})");
                    }
                    MemberAlias::ToLower => {
                        if take_args {
                            self.call_args()?;
                        }
                        value = format!("to_lower({value})");
                    }
                    MemberAlias::Len => {
                        if take_args {
                            self.call_args()?;
                        }
                        value = format!("len({value})");
                    }
                    MemberAlias::Trim => {
                        if take_args {
                            self.call_args()?;
                        }
                        value = mutator_block(&value, "trim", &[]);
                    }
                    MemberAlias::Replace => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = mutator_block(&value, "replace", &args);
                    }
                    MemberAlias::Split => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = format!(
                            "{{ let __t = ({value}); __t.split({}) }}",
                            args.first().cloned().unwrap_or_else(|| "\",\"".to_string())
                        )
                    }
                    MemberAlias::Substring => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = substring_call(&value, &args, false);
                    }
                    MemberAlias::IndexOf => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = format!(
                            "index_of({value}, {})",
                            args.first().cloned().unwrap_or_else(|| "\"\"".to_string())
                        );
                    }
                    MemberAlias::Contains => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = format!(
                            "contains({value}, {})",
                            args.first().cloned().unwrap_or_else(|| "\"\"".to_string())
                        );
                    }
                    MemberAlias::StartsWith => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = format!(
                            "starts_with({value}, {})",
                            args.first().cloned().unwrap_or_else(|| "\"\"".to_string())
                        );
                    }
                    MemberAlias::EndsWith => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        value = format!(
                            "ends_with({value}, {})",
                            args.first().cloned().unwrap_or_else(|| "\"\"".to_string())
                        );
                    }
                    MemberAlias::Equals => {
                        let args = if take_args {
                            self.call_args()?
                        } else {
                            Vec::new()
                        };
                        let right = args.first().cloned().unwrap_or_else(|| "()".to_string());
                        value = format!("({value}) == ({right})");
                    }
                    MemberAlias::ToString => {
                        if take_args {
                            self.call_args()?;
                        }
                        value = format!("to_string({value})");
                    }
                    MemberAlias::Identity => {
                        if take_args {
                            self.call_args()?;
                        }
                    }
                }
            }
        }
    }

    /// Scan a member chain from the pending `.`: names, call-ness. Consumes
    /// only the chain (arguments are consumed by the aliases).
    fn scan_member_chain(&mut self) -> Result<MemberChain, LowerError> {
        let mut names = Vec::new();
        let mut dots = 0;
        let mut call = false;
        loop {
            if self.peek() != Some('.') {
                break;
            }
            self.pos += 1;
            dots += 1;
            let Some(name) = self.ident() else {
                return Err(LowerError::Open("member chain without a name".to_string()));
            };
            names.push(name);
            self.skip_trivia();
            if self.peek() == Some('(') {
                call = true;
                break;
            }
            if self.peek() != Some('.') {
                break;
            }
        }
        Ok(MemberChain { names, dots, call })
    }

    fn call_args(&mut self) -> Result<Vec<String>, LowerError> {
        self.skip_trivia();
        if self.peek() != Some('(') {
            return Err(LowerError::Open("expected '(' for the call".to_string()));
        }
        self.pos += 1;
        let mut args = Vec::new();
        self.skip_trivia();
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            args.push(self.parse_expr()?);
            self.skip_trivia();
            if self.eat(",") {
                continue;
            }
            if self.eat(")") {
                return Ok(args);
            }
            return Err(LowerError::Open("unterminated call arguments".to_string()));
        }
    }

    fn parse_primary(&mut self) -> Result<String, LowerError> {
        self.skip_trivia();
        let Some(c) = self.peek() else {
            return Err(LowerError::Open("unexpected end of formula".to_string()));
        };
        // Positive ring-3 identifications.
        if self
            .peek_ident()
            .is_some_and(|w| w.eq_ignore_ascii_case("new"))
            && matches!(self.peek_at(3), Some(c) if c.is_whitespace())
        {
            self.pos += 4;
            self.skip_trivia();
            if self
                .peek_ident()
                .is_some_and(|w| w.eq_ignore_ascii_case("date"))
            {
                // The JS builtin date is a ring-2 alias; any other class
                // instantiation is a foreign runtime.
                self.pos += 4;
                self.skip_trivia();
                if self.peek() == Some('(') {
                    self.pos += 1;
                    self.skip_trivia();
                    if !self.eat(")") {
                        let _ = self.parse_expr()?;
                        self.skip_trivia();
                        if !self.eat(")") {
                            return Err(LowerError::Open(
                                "unterminated Date() arguments".to_string(),
                            ));
                        }
                    }
                }
                return Ok("now()".to_string());
            }
            return Err(LowerError::OutOfScope {
                reason: crate::out_of_scope::FOREIGN_RUNTIME,
                detail: "class instantiation beyond the aliases".to_string(),
            });
        }
        if self.starts_with("Packages.") {
            return Err(LowerError::OutOfScope {
                reason: crate::out_of_scope::FOREIGN_RUNTIME,
                detail: "Java access through Packages.*".to_string(),
            });
        }
        if self.starts_with("Code.") {
            return Err(LowerError::OutOfScope {
                reason: crate::out_of_scope::FOREIGN_RUNTIME,
                detail: "RDL custom code member".to_string(),
            });
        }
        // Data references: the host maps its own syntax from this position.
        match self.host.map_ref(self.pos, &self.src) {
            Some(Ok(mapped)) => {
                self.pos = mapped.end;
                return Ok(mapped.script);
            }
            Some(Err(err)) => return Err(err),
            None => {}
        }
        if c.is_ascii_digit() {
            return self.number_literal();
        }
        if c == '"' || (c == '\'' && !self.dialect.basic) {
            return self.string_literal(c);
        }
        if self.dialect.hash_dates && c == '#' {
            return self.date_literal();
        }
        if c == '(' {
            self.pos += 1;
            let inner = self.parse_expr()?;
            self.skip_trivia();
            if !self.eat(")") {
                return Err(LowerError::Open("unterminated '('".to_string()));
            }
            return Ok(format!("({inner})"));
        }
        // Crystal syntax: `If cond Then a Else b` is an expression as well as
        // a statement. `If (cond) Then ...` is the same form with a
        // parenthesized condition; `If(cond, a, b)` is the function form and
        // falls through to `resolve_call` (aliased to `IIf`).
        if self
            .peek_ident()
            .is_some_and(|word| word.eq_ignore_ascii_case("if"))
        {
            let save = self.pos;
            self.eat_keyword("if");
            self.skip_trivia();
            if self.peek() == Some('(') {
                if let Ok(cond) = self.parse_expr() {
                    self.skip_trivia();
                    if self.eat_keyword("then") {
                        return self.parse_if_branches(cond);
                    }
                }
                self.pos = save;
            } else {
                let cond = self.parse_expr()?;
                if !self.eat_keyword("then") {
                    return Err(LowerError::Open("If expression without Then".to_string()));
                }
                return self.parse_if_branches(cond);
            }
        }
        if c == '[' {
            // Array literal (Crystal/JS).
            self.pos += 1;
            let mut items = Vec::new();
            self.skip_trivia();
            if self.eat("]") {
                return Ok("[]".to_string());
            }
            loop {
                items.push(self.parse_expr()?);
                self.skip_trivia();
                if self.eat(",") {
                    continue;
                }
                if self.eat("]") {
                    return Ok(format!("[{}]", items.join(", ")));
                }
                return Err(LowerError::Open("unterminated array literal".to_string()));
            }
        }
        if let Some(word) = self.ident() {
            return self.ident_primary(word);
        }
        Err(LowerError::Open(format!(
            "unexpected token at {:?}",
            self.rest_prefix()
        )))
    }

    /// The branches of an `If ... Then ... [Else ...]` expression (the
    /// condition already parsed and `Then` consumed). A missing `Else` yields
    /// the empty string: Crystal's valueless branch is Null, which string
    /// concatenation reads as empty.
    fn parse_if_branches(&mut self, cond: String) -> Result<String, LowerError> {
        let then = self.parse_expr()?;
        let otherwise = if self.eat_keyword("else") {
            self.parse_expr()?
        } else {
            "\"\"".to_string()
        };
        Ok(format!("if ({cond}) {{ {then} }} else {{ {otherwise} }}"))
    }

    fn ident_primary(&mut self, word: String) -> Result<String, LowerError> {
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            "true" | "false" => return Ok(lower),
            "null" | "nothing" | "nil" => return Ok("()".to_string()),
            _ => {}
        }
        self.skip_trivia();
        // Crystal's print-state names are valid without parentheses
        // (`RecordNumber Mod 2`), unlike the callable aliases. They lower to
        // the same cursor calls the parenthesized form uses.
        if self.peek() != Some('(')
            && let Some(alias) = bare_print_state(&lower)
        {
            return Ok(format!("{alias}()"));
        }
        if self.peek() == Some('(') {
            return self.resolve_call(&word);
        }
        if self.peek() == Some('.') && !self.dialect.member_calls {
            // A qualified name outside the member-call dialects: Crystal UFL
            // (additional-function) calls, VB/token custom library calls.
            let mut chain = vec![word];
            while self.peek() == Some('.') {
                self.pos += 1;
                let Some(name) = self.ident() else {
                    return Err(LowerError::Open("dotted name without an end".to_string()));
                };
                chain.push(name);
                self.skip_trivia();
            }
            if self.peek() == Some('(') {
                let reason = if self.dialect.statements && !self.dialect.basic {
                    crate::out_of_scope::NATIVE_LIBRARY
                } else {
                    crate::out_of_scope::FOREIGN_RUNTIME
                };
                return Err(LowerError::OutOfScope {
                    reason,
                    detail: format!("qualified call '{}'", chain.join(".")),
                });
            }
            return Err(LowerError::Open(format!(
                "unknown identifier '{}' (no alias yet)",
                chain.join(".")
            )));
        }
        if self.dialect.member_calls && self.peek() == Some('.') {
            // A qualified name in the Java/JS/.NET dialects goes through the
            // postfix member chain: a class call beyond the aliases is ring 3
            // (identified there), BCL `Math` is ring 2, and an aliased member
            // on an unknown receiver stays Open (it has no value).
            let mut segments = 0;
            let mut offset = self.peek_ident_whitespace();
            while self.peek_at(offset) == Some('.') {
                offset += 1;
                while matches!(self.peek_at(offset), Some(c) if c.is_whitespace()) {
                    offset += 1;
                }
                if !self
                    .peek_at(offset)
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                {
                    break;
                }
                while self
                    .peek_at(offset)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    offset += 1;
                }
                segments += 1;
            }
            if segments >= 2 || word.eq_ignore_ascii_case("Math") {
                return Ok(word);
            }
            return Err(LowerError::Open(format!(
                "unknown identifier '{word}' (no alias yet)"
            )));
        }
        if self.dialect.statements {
            // A declared script variable (Crystal statements track names).
            return Ok(word);
        }
        Err(LowerError::Open(format!(
            "unknown identifier '{word}' (no alias yet)"
        )))
    }

    fn number_literal(&mut self) -> Result<String, LowerError> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.pos += 1;
        }
        if matches!(self.peek(), Some('e') | Some('E'))
            && matches!(self.peek_at(1), Some('0'..='9') | Some('+') | Some('-'))
        {
            self.pos += 1;
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.pos += 1;
            }
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let text: String = self.src[start..self.pos].iter().collect();
        if text.contains('.') {
            // Fractional literals ride on Decimal: f64 is never used on money.
            Ok(format!("parse_decimal(\"{text}\")"))
        } else {
            Ok(text)
        }
    }

    fn string_literal(&mut self, quote: char) -> Result<String, LowerError> {
        self.pos += 1;
        let mut out = String::from("\"");
        loop {
            let Some(c) = self.peek() else {
                return Err(LowerError::Open("unterminated string literal".to_string()));
            };
            self.pos += 1;
            match c {
                '\\' if quote != '\'' => {
                    let Some(esc) = self.peek() else {
                        return Err(LowerError::Open("trailing backslash".to_string()));
                    };
                    self.pos += 1;
                    out.push('\\');
                    out.push(esc);
                }
                c if c == quote => {
                    // VB doubles the quote ("it""s"); Crystal/JS escape with \.
                    if self.dialect.basic && quote == '"' && self.peek() == Some('"') {
                        self.pos += 1;
                        out.push('"');
                        continue;
                    }
                    out.push('"');
                    return Ok(out);
                }
                '\n' | '\r' => {
                    return Err(LowerError::Open("unterminated string literal".to_string()));
                }
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                other => out.push(other),
            }
        }
    }

    fn date_literal(&mut self) -> Result<String, LowerError> {
        self.pos += 1; // '#'
        let start = self.pos;
        while self.peek().is_some_and(|c| c != '#') {
            self.pos += 1;
        }
        if self.peek() != Some('#') {
            return Err(LowerError::Open("unterminated #date# literal".to_string()));
        }
        let text: String = self.src[start..self.pos].iter().collect();
        self.pos += 1;
        let trimmed = text.trim();
        if trimmed.contains(':') {
            Ok(format!("c_datetime(\"{trimmed}\")"))
        } else {
            Ok(format!("c_date(\"{trimmed}\")"))
        }
    }

    // ------------------------------------------------------------------
    // Calls: aggregates, alias table, specials
    // ------------------------------------------------------------------

    fn resolve_call(&mut self, name: &str) -> Result<String, LowerError> {
        let lower = name.to_ascii_lowercase();
        // Aggregates first (docs/EXPRESSIONS.md §2.3): a totals[] record plus a
        // call — never a script loop.
        if lower == "count" {
            return Err(LowerError::Open(COUNT_VALUE_SEMANTICS.to_string()));
        }
        if let Some(kind) = aggregate_kind(&lower) {
            return self.aggregate_call(kind, name);
        }
        match lower.as_str() {
            // ── control-flow helpers ─────────────────────────────────────
            "iif" | "if" => {
                let args = self.call_args()?;
                if args.len() != 3 {
                    return Err(LowerError::Open("IIf needs three arguments".to_string()));
                }
                Ok(format!(
                    "if ({}) {{ {} }} else {{ {} }}",
                    args[0], args[1], args[2]
                ))
            }
            "switch" => switch_chain(&self.call_args()?),
            "choose" => {
                let args = self.call_args()?;
                if args.is_empty() {
                    return Err(LowerError::Open("Choose needs an index".to_string()));
                }
                let index = args[0].clone();
                let mut out = "()".to_string();
                for (position, value) in args[1..].iter().enumerate().rev() {
                    out = format!(
                        "if ({index} == {}) {{ {value} }} else {{ {out} }}",
                        position + 1
                    );
                }
                Ok(out)
            }

            // ── strings ──────────────────────────────────────────────────
            "uppercase" | "ucase" | "toupper" => one_arg_call(self, "to_upper"),
            "lowercase" | "lcase" | "tolower" => one_arg_call(self, "to_lower"),
            "length" | "len" => {
                let args = self.call_args()?;
                Ok(format!(
                    "len({})",
                    args.first().unwrap_or(&"()".to_string())
                ))
            }
            "mid" => mid_call(&self.call_args()?, self.dialect.one_based_strings),
            "left" => {
                let args = self.call_args()?;
                if args.len() != 2 {
                    return Err(LowerError::Open("Left needs two arguments".to_string()));
                }
                Ok(format!("sub_string({}, 0, {})", args[0], args[1]))
            }
            "right" => {
                let args = self.call_args()?;
                if args.len() != 2 {
                    return Err(LowerError::Open("Right needs two arguments".to_string()));
                }
                Ok(format!(
                    "sub_string({}, len({}) - {}, len({}))",
                    args[0], args[0], args[1], args[0]
                ))
            }
            "instr" => instr_call(&self.call_args()?, self.dialect.one_based_strings),
            "instrrev" => {
                let args = self.call_args()?;
                if args.len() < 2 {
                    return Err(LowerError::Open("InStrRev needs two arguments".to_string()));
                }
                Ok(format!("instr_rev({}, {})", args[0], args[1]))
            }
            "replace" => {
                let args = self.call_args()?;
                if args.len() != 3 {
                    return Err(LowerError::Open(
                        "Replace needs three arguments".to_string(),
                    ));
                }
                Ok(mutator_block(
                    &args[0],
                    "replace",
                    &[args[1].clone(), args[2].clone()],
                ))
            }
            "split" => {
                let args = self.call_args()?;
                if args.len() != 2 {
                    return Err(LowerError::Open("Split needs two arguments".to_string()));
                }
                Ok(format!(
                    "{{ let __t = ({}); __t.split({}) }}",
                    args[0], args[1]
                ))
            }
            "trim" | "trim$" => {
                let args = self.call_args()?;
                Ok(mutator_block(
                    args.first().unwrap_or(&"()".to_string()),
                    "trim",
                    &[],
                ))
            }
            "ltrim" => {
                let args = self.call_args()?;
                Ok(mutator_block(
                    args.first().unwrap_or(&"()".to_string()),
                    "trim_start",
                    &[],
                ))
            }
            "rtrim" => {
                let args = self.call_args()?;
                Ok(mutator_block(
                    args.first().unwrap_or(&"()".to_string()),
                    "trim_end",
                    &[],
                ))
            }

            // ── conversion / inspection / pattern ────────────────────────
            "cstr" | "totext" | "str" | "tostring" | "cstr$" => {
                let args = self.call_args()?;
                lower_text_conversion(&args)
            }
            "cnum" | "cdbl" | "ccur" | "tonumber" | "val" => {
                let args = self.call_args()?;
                Ok(format!(
                    "parse_decimal(c_str({}))",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "cint" | "toint" => {
                let args = self.call_args()?;
                Ok(format!(
                    "c_int({})",
                    args.first().unwrap_or(&"()".to_string())
                ))
            }
            "cbool" | "toboolean" => {
                let args = self.call_args()?;
                Ok(format!(
                    "c_bool({})",
                    args.first().unwrap_or(&"()".to_string())
                ))
            }
            "numerictext" => {
                let args = self.call_args()?;
                Ok(format!(
                    "numeric_text({})",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "chr" => {
                let args = self.call_args()?;
                Ok(format!("chr({})", args.first().unwrap_or(&"0".to_string())))
            }
            "asc" | "ascii" => {
                let args = self.call_args()?;
                Ok(format!(
                    "asc({})",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "strreverse" => {
                let args = self.call_args()?;
                Ok(format!(
                    "str_reverse({})",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "join" => {
                let args = self.call_args()?;
                Ok(format!(
                    "join_arr({}, {})",
                    args.first().unwrap_or(&"[]".to_string()),
                    args.get(1).unwrap_or(&"\",\"".to_string())
                ))
            }
            "space" => {
                let args = self.call_args()?;
                Ok(format!(
                    "space({})",
                    args.first().unwrap_or(&"0".to_string())
                ))
            }
            "strcomp" => {
                let args = self.call_args()?;
                Ok(format!(
                    "str_comp({}, {})",
                    args.first().unwrap_or(&"\"\"".to_string()),
                    args.get(1).unwrap_or(&"\"\"".to_string())
                ))
            }
            "isnull" | "isnothing" => {
                let args = self.call_args()?;
                Ok(format!(
                    "is_nil({})",
                    args.first().unwrap_or(&"()".to_string())
                ))
            }
            "isarray" => {
                let args = self.call_args()?;
                Ok(format!(
                    "is_array({})",
                    args.first().unwrap_or(&"()".to_string())
                ))
            }
            "picture" => Err(LowerError::Open(
                "Picture format masks are the WP6 format golden".to_string(),
            )),

            // ── math ─────────────────────────────────────────────────────
            "abs" => self.arg0("abs"),
            "int" => self.arg0("floor"),
            "fix" => self.arg0("c_int"),
            "round" => {
                let args = self.call_args()?;
                match args.len() {
                    1 => Ok(format!("round({})", args[0])),
                    2 => Ok(format!("round({}, {})", args[0], args[1])),
                    _ => Err(LowerError::Open(
                        "Round needs one or two arguments".to_string(),
                    )),
                }
            }
            "sqrt" => self.arg0("sqrt"),
            "exp" => self.arg0("exp"),
            "log" | "ln" => self.arg0("log"),
            "log10" => self.arg0("log10"),
            "sin" => self.arg0("sin"),
            "cos" => self.arg0("cos"),
            "tan" => self.arg0("tan"),
            "sign" => self.arg0("sign"),
            "min" => self.arg01("min"),
            "max" => self.arg01("max"),
            "rnd" | "rand" => {
                self.call_args()?;
                Ok("rand()".to_string())
            }

            // ── calendar ─────────────────────────────────────────────────
            "date" => {
                let args = self.call_args()?;
                match args.len() {
                    0 => Ok("today()".to_string()),
                    // Crystal `Date(value)` converts a date/datetime value; the
                    // engine's `c_date` parses the ISO string form.
                    1 => Ok(format!("c_date({})", args[0])),
                    3 => Ok(format!(
                        "date_serial({}, {}, {})",
                        args[0], args[1], args[2]
                    )),
                    _ => Err(LowerError::Open(
                        "Date() takes zero, one or three arguments".to_string(),
                    )),
                }
            }
            "dateserial" => {
                let args = self.call_args()?;
                Ok(format!(
                    "date_serial({}, {}, {})",
                    args.first().unwrap_or(&"0".to_string()),
                    args.get(1).unwrap_or(&"1".to_string()),
                    args.get(2).unwrap_or(&"1".to_string())
                ))
            }
            "time" | "timeserial" => {
                let args = self.call_args()?;
                match args.len() {
                    0 => Ok("now()".to_string()),
                    3 => Ok(format!(
                        "time_serial({}, {}, {})",
                        args[0], args[1], args[2]
                    )),
                    _ => Err(LowerError::Open(
                        "Time() takes zero or three arguments".to_string(),
                    )),
                }
            }
            "datetimeserial" => {
                let args = self.call_args()?;
                Ok(format!(
                    "datetime_serial({}, {}, {}, {}, {}, {})",
                    args.first().unwrap_or(&"0".to_string()),
                    args.get(1).unwrap_or(&"1".to_string()),
                    args.get(2).unwrap_or(&"1".to_string()),
                    args.get(3).unwrap_or(&"0".to_string()),
                    args.get(4).unwrap_or(&"0".to_string()),
                    args.get(5).unwrap_or(&"0".to_string())
                ))
            }
            "datevalue" | "cdate" | "todate" | "parsedate" => {
                let args = self.call_args()?;
                Ok(format!(
                    "c_date({})",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "timevalue" | "totime" | "ctime" => {
                let args = self.call_args()?;
                Ok(format!(
                    "c_time({})",
                    args.first().unwrap_or(&"\"\"".to_string())
                ))
            }
            "now" | "currentdatetime" | "timestamp" => {
                self.call_args()?;
                Ok("now()".to_string())
            }
            "today" => {
                self.call_args()?;
                Ok("today()".to_string())
            }
            "dateadd" => {
                let args = self.call_args()?;
                if args.len() != 3 {
                    return Err(LowerError::Open(
                        "DateAdd needs three arguments".to_string(),
                    ));
                }
                Ok(format!("date_add({}, {}, {})", args[0], args[1], args[2]))
            }
            "datediff" => {
                let args = self.call_args()?;
                if args.len() != 3 {
                    return Err(LowerError::Open(
                        "DateDiff needs three arguments".to_string(),
                    ));
                }
                Ok(format!("date_diff({}, {}, {})", args[0], args[1], args[2]))
            }
            "edate" => {
                let args = self.call_args()?;
                Ok(format!(
                    "e_date({}, {})",
                    args.first().unwrap_or(&"()".to_string()),
                    args.get(1).unwrap_or(&"0".to_string())
                ))
            }
            "networkdays" => {
                let args = self.call_args()?;
                Ok(format!(
                    "network_days({}, {})",
                    args.first().unwrap_or(&"()".to_string()),
                    args.get(1).unwrap_or(&"()".to_string())
                ))
            }
            "year" | "month" | "day" | "hour" | "minute" | "second" => self.arg0(&lower),
            "weekday" | "dayofweek" => self.arg0("weekday"),

            // ── print state (cursor aliases) ─────────────────────────────
            "pagenumber" => self.noargs("page_number"),
            "totalpagecount" | "totalpages" => self.noargs("total_pages"),
            "recordnumber" => self.noargs("record_number"),
            "groupnumber" => self.noargs("group_number"),
            "onfirstrecord" => self.noargs("on_first_record"),
            "onlastrecord" => self.noargs("on_last_record"),
            "previous" => self.arg0("previous"),
            "next" => self.arg0("next"),
            "whileprintingrecords" | "whilereadingrecords" | "beforereadingrecords" => {
                // Evaluation-time attributes: no-ops on the cursor; the pass is
                // an attribute of the binding (docs/RUNTIME.md).
                self.call_args()?;
                Ok("()".to_string())
            }
            "printdate" => self.noargs("print_date"),
            "printtime" => self.noargs("print_time"),
            "modificationdate" => self.noargs("modification_date"),
            "modificationtime" => self.noargs("modification_time"),
            "datadate" => self.noargs("data_date"),
            "datatime" => self.noargs("data_time"),
            "reporttitle" => self.noargs("report_title"),
            "reportcomments" => self.noargs("report_comments"),
            "fileauthor" => self.noargs("file_author"),
            "filepath" => self.noargs("file_path"),
            "filecreationdate" => self.noargs("file_creation_date"),
            "recordselectionformula" => self.noargs("record_selection_formula"),
            "groupselectionformula" => self.noargs("group_selection_formula"),

            // ── financial ────────────────────────────────────────────────
            "fv" | "pv" | "pmt" | "sln" | "syd" | "ddb" | "npv" => {
                let args = self.call_args()?;
                Ok(format!("{lower}({})", args.join(", ")))
            }
            "nper" => {
                let args = self.call_args()?;
                Ok(format!("n_per({})", args.join(", ")))
            }
            "rate" | "ipmt" | "ppmt" => Err(LowerError::Open(format!(
                "financial function '{name}' has no alias yet"
            ))),

            // ── cursor access by function form ───────────────────────────
            "field" | "param" => {
                let args = self.call_args()?;
                Ok(format!("{lower}({})", args.join(", ")))
            }
            "total" => {
                let args = self.call_args()?;
                Ok(format!("total({})", args.join(", ")))
            }

            // Everything else: a ring-2 hole (Open), or a qualified UFL call.
            _ => {
                if name.contains('.') {
                    return Err(LowerError::OutOfScope {
                        reason: crate::out_of_scope::NATIVE_LIBRARY,
                        detail: format!("additional-function (UFL) call '{name}'"),
                    });
                }
                Err(LowerError::Open(format!(
                    "function '{name}' has no alias yet"
                )))
            }
        }
    }

    /// An aggregate inside the formula: the whole-formula WP4 shape extends to
    /// the in-formula case — a `totals[]` record plus a `total("id")` call.
    fn aggregate_call(&mut self, kind: TotalKind, name: &str) -> Result<String, LowerError> {
        self.skip_trivia();
        if self.peek() != Some('(') {
            return Err(LowerError::Open(format!(
                "aggregate '{name}' without arguments"
            )));
        }
        self.pos += 1;
        let Some(arg) = self.single_ref_arg()? else {
            return Err(LowerError::Open(format!(
                "aggregate '{name}' does not aggregate a single field; evaluate it in the data pipeline"
            )));
        };
        self.skip_trivia();
        if self.peek() == Some(',') {
            // An explicit scope argument (e.g. Crystal `Sum({x}, {group})`)
            // stays `Open`: formula-scope aggregates are not part of the
            // lowered shape — the group buckets exist (WP8) for placed
            // summaries, not for in-formula scope arguments.
            return Err(LowerError::Open(format!(
                "aggregate '{name}' has an explicit scope argument; evaluate it in the data pipeline"
            )));
        }
        if self.peek() != Some(')') {
            return Err(LowerError::Open("unterminated aggregate call".to_string()));
        }
        self.pos += 1;
        let id = self.host.register_aggregate(kind, &arg.path, name);
        Ok(format!("total(\"{id}\")"))
    }

    /// The aggregate argument: exactly one data reference (nothing else).
    fn single_ref_arg(&mut self) -> Result<Option<Mapped>, LowerError> {
        self.skip_trivia();
        let mapped = match self.host.map_ref(self.pos, &self.src) {
            Some(Ok(mapped)) => mapped,
            Some(Err(err)) => return Err(err),
            None => return Ok(None),
        };
        self.pos = mapped.end;
        self.skip_trivia();
        if self.peek() == Some(')') {
            return Ok(Some(mapped));
        }
        Ok(None)
    }

    /// Emit `name(arg0)`, consuming the argument list.
    fn arg0(&mut self, name: &str) -> Result<String, LowerError> {
        let args = self.call_args()?;
        Ok(format!(
            "{name}({})",
            args.first().unwrap_or(&"()".to_string())
        ))
    }

    /// Emit `name(arg0, arg1)`, consuming the argument list.
    fn arg01(&mut self, name: &str) -> Result<String, LowerError> {
        let args = self.call_args()?;
        Ok(format!(
            "{name}({}, {})",
            args.first().unwrap_or(&"0".to_string()),
            args.get(1).unwrap_or(&"0".to_string())
        ))
    }

    /// Emit `name()` for a no-argument alias, consuming the empty list.
    fn noargs(&mut self, name: &str) -> Result<String, LowerError> {
        self.call_args()?;
        Ok(format!("{name}()"))
    }

    // ------------------------------------------------------------------
    // Statements (Crystal / Basic)
    // ------------------------------------------------------------------

    fn parse_statements(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        stop: &[&str],
    ) -> Result<bool, LowerError> {
        loop {
            self.skip_trivia();
            while self.peek() == Some(';') || self.peek() == Some(':') {
                self.pos += 1;
                self.skip_trivia();
            }
            if self.pos >= self.src.len() || self.peek() == Some(')') {
                return Ok(false);
            }
            if stop.iter().any(|word| self.keyword_starts(word)) {
                return Ok(true);
            }
            if self.parse_statement(out, vars, stop)? {
                return Ok(true);
            }
        }
    }

    /// Stop-word check without consuming (`Wend`, `End If`, …).
    fn keyword_starts(&self, word: &str) -> bool {
        let mut parts = word.split_whitespace();
        let Some(first) = parts.next() else {
            return false;
        };
        // Cheap textual prefix check: "Wend" / "End If" / "End Select" …
        let mut offset = 0;
        for (index, expected) in first.chars().enumerate() {
            let Some(actual) = self.peek_at(index) else {
                return false;
            };
            if !actual.eq_ignore_ascii_case(&expected) {
                return false;
            }
            offset = index + 1;
        }
        if let Some(second) = parts.next() {
            while matches!(self.peek_at(offset), Some(c) if c.is_whitespace()) {
                offset += 1;
            }
            for expected in second.chars() {
                let Some(actual) = self.peek_at(offset) else {
                    return false;
                };
                if !actual.eq_ignore_ascii_case(&expected) {
                    return false;
                }
                offset += 1;
            }
        }
        // Must end at a word boundary.
        !self
            .peek_at(offset)
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    }

    /// One statement; `Ok(true)` = a stop word is pending (unconsumed).
    fn parse_statement(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        stop: &[&str],
    ) -> Result<bool, LowerError> {
        self.skip_trivia();
        // Scope keywords.
        let mut scope = Track::Local;
        if self.eat_keyword("global") {
            scope = Track::Global;
        } else if self.eat_keyword("shared") {
            scope = Track::Shared;
        } else if self.eat_keyword("local") {
            scope = Track::Local;
        }
        if let Some(emitted) = self.try_declaration(&scope, vars)? {
            out.push_str(&emitted);
            out.push(';');
            return Ok(false);
        }
        if scope != Track::Local {
            return Err(LowerError::Open(
                "Global/Shared must declare a variable".to_string(),
            ));
        }
        if self.eat_keyword("if") {
            return self.parse_if(out, vars, stop);
        }
        if self.eat_keyword("while") {
            let cond = self.parse_expr()?;
            if !self.eat_keyword("do") {
                return Err(LowerError::Open("While without Do".to_string()));
            }
            self.skip_trivia();
            if self.peek() == Some('(') {
                // Crystal syntax: the loop body is a parenthesized block.
                self.pos += 1;
                out.push_str(&format!("while ({cond}) {{ "));
                self.parse_statements(out, vars, &[])?;
                if !self.eat(")") {
                    return Err(LowerError::Open("unterminated While body".to_string()));
                }
                self.eat_keyword("wend");
                out.push_str(" }");
                return Ok(false);
            }
            out.push_str(&format!("while ({cond}) {{ "));
            self.parse_statements(out, vars, &["wend"])?;
            self.eat_keyword("wend");
            out.push_str(" }");
            return Ok(false);
        }
        if self.eat_keyword("do") {
            return self.parse_do(out, vars, stop);
        }
        if self.eat_keyword("for") {
            return self.parse_for(out, vars, stop);
        }
        if self.eat_keyword("select") {
            if !self.eat_keyword("case") {
                return Err(LowerError::Open("Select without Case".to_string()));
            }
            return self.parse_select(out, vars, stop);
        }
        // The caller's stop words (`Wend`, `End If`, `Case`, …) are pending.
        for word in [
            "Wend",
            "End If",
            "End Select",
            "Loop",
            "Next",
            "Case",
            "Default",
            "Else",
        ] {
            if self.keyword_starts(word) {
                return Ok(true);
            }
        }
        // Assignment or expression statement.
        let start = self.pos;
        let Some(name) = self.ident() else {
            // A statement may start with any expression (e.g. a string
            // literal) — Crystal formulas are statement sequences.
            self.pos = start;
            let expr = self.parse_expr()?;
            out.push_str(&expr);
            out.push(';');
            return Ok(false);
        };
        self.skip_trivia();
        if self.starts_with(":=") || (self.dialect.basic && self.starts_with("=")) {
            self.pos += if self.starts_with(":=") { 2 } else { 1 };
            let value = self.parse_expr()?;
            let assignment = match vars.track(&name) {
                Track::Global => format!("global_var(\"{name}\", {value});"),
                Track::Shared => format!("shared_var(\"{name}\", {value});"),
                Track::Local => format!("{name} = ({value});"),
            };
            out.push_str(&assignment);
            return Ok(false);
        }
        self.pos = start;
        let expr = self.parse_expr()?;
        out.push_str(&expr);
        out.push(';');
        Ok(false)
    }

    /// `[Local|Global|Shared] TypeVar name [:= e]` / `Dim name As T`.
    fn try_declaration(
        &mut self,
        scope: &Track,
        vars: &mut Vars,
    ) -> Result<Option<String>, LowerError> {
        if !self.dialect.basic {
            const TYPES: [(&str, &str); 7] = [
                ("numbervar", "parse_decimal(\"0\")"),
                ("currencyvar", "parse_decimal(\"0\")"),
                ("stringvar", "\"\""),
                ("booleanvar", "false"),
                ("datevar", "()"),
                ("datetimevar", "()"),
                ("timevar", "()"),
            ];
            for (word, default) in TYPES {
                if self.eat_keyword(word) {
                    let Some(name) = self.ident() else {
                        return Err(LowerError::Open(format!(
                            "declaration '{word}' without a variable name"
                        )));
                    };
                    let name = name.to_ascii_lowercase();
                    match scope {
                        Track::Global => vars.globals.push(name.clone()),
                        Track::Shared => vars.shared.push(name.clone()),
                        Track::Local => vars.locals.push(name.clone()),
                    }
                    self.skip_trivia();
                    let init = if self.starts_with(":=") {
                        self.pos += 2;
                        self.parse_expr()?
                    } else {
                        default.to_string()
                    };
                    let emitted = match scope {
                        Track::Global => format!("global_var(\"{name}\", {init})"),
                        Track::Shared => format!("shared_var(\"{name}\", {init})"),
                        Track::Local => format!("let {name} = ({init})"),
                    };
                    return Ok(Some(emitted));
                }
            }
            if self.eat_keyword("rangevar") || self.eat_keyword("arrayvar") {
                return Err(LowerError::Open(
                    "RangeVar/ArrayVar declarations have no alias yet".to_string(),
                ));
            }
            return Ok(None);
        }
        // Basic: Dim name As Type
        if self.eat_keyword("redim") {
            return Err(LowerError::Open("ReDim has no alias yet".to_string()));
        }
        if self.eat_keyword("dim") {
            let Some(name) = self.ident() else {
                return Err(LowerError::Open("Dim without a variable name".to_string()));
            };
            let name = name.to_ascii_lowercase();
            if !self.eat_keyword("as") {
                return Err(LowerError::Open("Dim without As".to_string()));
            }
            let default = if self.eat_keyword("number")
                || self.eat_keyword("currency")
                || self.eat_keyword("double")
                || self.eat_keyword("int")
                || self.eat_keyword("integer")
            {
                "parse_decimal(\"0\")".to_string()
            } else if self.eat_keyword("string") {
                "\"\"".to_string()
            } else if self.eat_keyword("boolean") {
                "false".to_string()
            } else if self.eat_keyword("date") || self.eat_keyword("datetime") {
                "()".to_string()
            } else {
                return Err(LowerError::Open("Dim with an unsupported type".to_string()));
            };
            vars.locals.push(name.clone());
            self.skip_trivia();
            let init = if self.starts_with("=") && !self.starts_with("==") {
                self.pos += 1;
                self.parse_expr()?
            } else {
                default
            };
            return Ok(Some(format!("let {name} = ({init})")));
        }
        Ok(None)
    }

    fn parse_if(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        stop: &[&str],
    ) -> Result<bool, LowerError> {
        let cond = self.parse_expr()?;
        if !self.eat_keyword("then") {
            return Err(LowerError::Open("If without Then".to_string()));
        }
        out.push_str(&format!("if ({cond}) {{ "));
        self.parse_statements(out, vars, &["else", "else if", "end if"])?;
        if self.eat_keyword("end") && self.eat_keyword("if") {
            out.push_str(" }");
            return Ok(false);
        }
        if self.eat_keyword("else") {
            if self.eat_keyword("if") {
                out.push_str(" } else ");
                return self.parse_if(out, vars, stop);
            }
            out.push_str(" } else { ");
            self.parse_statements(out, vars, &["end if"])?;
            self.eat_keyword("end");
            self.eat_keyword("if");
            out.push_str(" }");
            return Ok(false);
        }
        // Crystal syntax: the If block closes when the formula (or the
        // enclosing block) ends — Basic requires End If.
        if self.dialect.basic && self.pos < self.src.len() && !stop.is_empty() {
            return Err(LowerError::Open("If without End If".to_string()));
        }
        out.push_str(" }");
        Ok(false)
    }

    fn parse_do(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        _stop: &[&str],
    ) -> Result<bool, LowerError> {
        if self.eat_keyword("while") {
            let cond = self.parse_expr()?;
            out.push_str(&format!("while ({cond}) {{ "));
            self.parse_statements(out, vars, &["loop"])?;
            self.eat_keyword("loop");
            out.push_str(" }");
            return Ok(false);
        }
        if self.eat_keyword("until") {
            let cond = self.parse_expr()?;
            out.push_str(&format!("while !({cond}) {{ "));
            self.parse_statements(out, vars, &["loop"])?;
            self.eat_keyword("loop");
            out.push_str(" }");
            return Ok(false);
        }
        out.push_str("do { ");
        self.parse_statements(out, vars, &["loop"])?;
        self.eat_keyword("loop");
        if self.eat_keyword("while") {
            let cond = self.parse_expr()?;
            out.push_str(&format!(" }} while ({cond});"));
            return Ok(false);
        }
        if self.eat_keyword("until") {
            let cond = self.parse_expr()?;
            out.push_str(&format!(" }} while !({cond});"));
            return Ok(false);
        }
        out.push_str(" } while (false);");
        Ok(false)
    }

    fn parse_for(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        _stop: &[&str],
    ) -> Result<bool, LowerError> {
        let Some(name) = self.ident() else {
            return Err(LowerError::Open("For without a variable".to_string()));
        };
        let name = name.to_ascii_lowercase();
        self.skip_trivia();
        if !(self.starts_with(":=") || self.starts_with("=")) {
            return Err(LowerError::Open("For without ':=' or '='".to_string()));
        }
        self.pos += if self.starts_with(":=") { 2 } else { 1 };
        let from = self.parse_expr()?;
        if !self.eat_keyword("to") {
            return Err(LowerError::Open("For without To".to_string()));
        }
        let to = self.parse_expr()?;
        let step = if self.eat_keyword("step") {
            Some(self.parse_expr()?)
        } else {
            None
        };
        vars.locals.push(name.clone());
        match step {
            None => {
                out.push_str(&format!("for {name} in range({from}, ({to}) + 1) {{ "));
                self.skip_trivia();
                if self.peek() == Some('(') {
                    self.pos += 1;
                    self.parse_statements(out, vars, &[])?;
                    if !self.eat("))") {
                        return Err(LowerError::Open("unterminated For body".to_string()));
                    }
                    self.eat_keyword("next");
                } else {
                    self.parse_statements(out, vars, &["next"])?;
                    self.eat_keyword("next");
                }
                out.push_str(" }");
            }
            Some(step) => {
                out.push_str(&format!(
                    "let {name} = ({from}); while {name} <= ({to}) {{ "
                ));
                self.parse_statements(out, vars, &["next"])?;
                self.eat_keyword("next");
                out.push_str(&format!("{name} += ({step}); }}"));
            }
        }
        Ok(false)
    }

    fn parse_select(
        &mut self,
        out: &mut String,
        vars: &mut Vars,
        _stop: &[&str],
    ) -> Result<bool, LowerError> {
        let value = self.parse_expr()?;
        out.push_str(&format!("let __sel = ({value}); "));
        let mut first = true;
        loop {
            if self.eat_keyword("default") {
                out.push_str(" else { ");
                self.parse_statements(out, vars, &["end select"])?;
                self.eat_keyword("end");
                self.eat_keyword("select");
                out.push_str(" }");
                return Ok(false);
            }
            if !self.eat_keyword("case") {
                self.eat_keyword("end");
                self.eat_keyword("select");
                out.push_str(" }");
                return Ok(false);
            }
            out.push_str(if first { "if " } else { " else if " });
            first = false;
            let mut condition = String::new();
            loop {
                let item = if self.eat_keyword("is") {
                    let op = if self.eat("=") {
                        "=="
                    } else if self.eat("<>") {
                        "!="
                    } else if self.eat("<=") {
                        "<="
                    } else if self.eat(">=") {
                        ">="
                    } else if self.eat("<") {
                        "<"
                    } else if self.eat(">") {
                        ">"
                    } else {
                        return Err(LowerError::Open("Case Is without an operator".to_string()));
                    };
                    let right = self.parse_expr()?;
                    format!("__sel {op} ({right})")
                } else {
                    let from = self.parse_expr()?;
                    if self.eat_keyword("to") {
                        let to = self.parse_expr()?;
                        format!("__sel >= ({from}) && __sel <= ({to})")
                    } else {
                        format!("__sel == ({from})")
                    }
                };
                if condition.is_empty() {
                    condition = item;
                } else {
                    condition = format!("{condition} || ({item})");
                }
                if !self.eat(",") {
                    break;
                }
            }
            out.push_str(&format!("({condition}) {{ "));
            self.parse_statements(out, vars, &["case", "default", "end select"])?;
        }
    }
}

struct MemberChain {
    names: Vec<String>,
    #[allow(dead_code)]
    dots: usize,
    call: bool,
}

enum MemberAlias {
    Identity,
    ToString,
    ToUpper,
    ToLower,
    Len,
    Trim,
    Replace,
    Split,
    Substring,
    IndexOf,
    Contains,
    StartsWith,
    EndsWith,
    Equals,
}

/// The print-state names Crystal accepts without parentheses; the lowered form
/// is the cursor call the parenthesized alias uses.
fn bare_print_state(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "pagenumber" => "page_number",
        "totalpagecount" | "totalpages" => "total_pages",
        "recordnumber" => "record_number",
        "groupnumber" => "group_number",
        "onfirstrecord" => "on_first_record",
        "onlastrecord" => "on_last_record",
        "printdate" => "print_date",
        "printtime" => "print_time",
        "modificationdate" => "modification_date",
        "modificationtime" => "modification_time",
        "datadate" => "data_date",
        "datatime" => "data_time",
        "reporttitle" => "report_title",
        _ => return None,
    })
}

fn member_alias(name: &str) -> Option<MemberAlias> {
    Some(match name.to_ascii_lowercase().as_str() {
        "value" => MemberAlias::Identity,
        "tostring" => MemberAlias::ToString,
        "touppercase" | "uppercase" => MemberAlias::ToUpper,
        "tolowercase" | "lowercase" => MemberAlias::ToLower,
        "length" => MemberAlias::Len,
        "trim" => MemberAlias::Trim,
        "replace" => MemberAlias::Replace,
        "split" => MemberAlias::Split,
        "substring" => MemberAlias::Substring,
        "indexof" => MemberAlias::IndexOf,
        "contains" => MemberAlias::Contains,
        "startswith" => MemberAlias::StartsWith,
        "endswith" => MemberAlias::EndsWith,
        "equals" => MemberAlias::Equals,
        _ => return None,
    })
}

/// A mapped data reference: the Rhai cursor call and the IR field path.
pub(crate) struct Mapped {
    pub script: String,
    pub path: String,
    pub end: usize,
}

/// `name(arg0)` / `name()` with the argument list consumed (helper for the
/// resolve_call arms that need `&mut self`).
fn one_arg_call(parser: &mut P, name: &str) -> Result<String, LowerError> {
    parser.arg0(name)
}

/// A mutating Rhai stdlib call as a block expression (trim/replace mutate the
/// receiver and return unit — formulas need the value).
fn mutator_block(receiver: &str, method: &str, args: &[String]) -> String {
    if args.is_empty() {
        format!("{{ let __t = ({receiver}); __t.{method}(); __t }}")
    } else {
        format!(
            "{{ let __t = ({receiver}); __t.{method}({}); __t }}",
            args.join(", ")
        )
    }
}

/// `Mid(s, start[, n])` / `.substring(a[, b])`.
fn substring_call(value: &str, args: &[String], one_based: bool) -> String {
    match args.len() {
        1 => {
            let start = if one_based {
                format!("({}) - 1", args[0])
            } else {
                args[0].clone()
            };
            format!("sub_string({value}, {start}, len({value}))")
        }
        2 => {
            let (start, len) = if one_based {
                (
                    format!("({}) - 1", args[0]),
                    format!("({}) - (({}) - 1)", args[1], args[0]),
                )
            } else {
                (args[0].clone(), format!("({}) - ({})", args[1], args[0]))
            };
            format!("sub_string({value}, {start}, {len})")
        }
        _ => format!("sub_string({value}, 0, len({value}))"),
    }
}

fn mid_call(args: &[String], one_based: bool) -> Result<String, LowerError> {
    match (args.len(), one_based) {
        (2, true) => Ok(format!(
            "sub_string({}, ({}) - 1, len({}))",
            args[0], args[1], args[0]
        )),
        (3, true) => Ok(format!(
            "sub_string({}, ({}) - 1, {})",
            args[0], args[1], args[2]
        )),
        (2, false) => Ok(format!(
            "sub_string({}, {}, len({}))",
            args[0], args[1], args[0]
        )),
        (3, false) => Ok(format!("sub_string({}, {}, {})", args[0], args[1], args[2])),
        _ => Err(LowerError::Open(
            "Mid needs two or three arguments".to_string(),
        )),
    }
}

fn instr_call(args: &[String], one_based: bool) -> Result<String, LowerError> {
    match (args.len(), one_based) {
        (2, true) => Ok(format!("index_of({}, {}) + 1", args[0], args[1])),
        (2, false) => Ok(format!("index_of({}, {})", args[0], args[1])),
        (3, true) => Ok(format!(
            "index_of(sub_string({}, ({}) - 1, len({})), {}) + {}",
            args[1], args[0], args[1], args[2], args[0]
        )),
        (3, false) => Err(LowerError::Open(
            "JS InStr with a start position has no alias yet".to_string(),
        )),
        _ => Err(LowerError::Open(
            "InStr needs two or three arguments".to_string(),
        )),
    }
}

/// `CStr`/`ToText` lowering (PR4): the one-argument form is the plain string
/// conversion; a literal pattern lowers to the shared `format_value` call; the
/// numeric `(value, decimals[, separator])` form composes the equivalent closed
/// number pattern. A non-literal argument has no import-time grammar check, so
/// it keeps its `Open` row instead of becoming a runtime surprise.
fn lower_text_conversion(args: &[String]) -> Result<String, LowerError> {
    match args.len() {
        0 => Ok("c_str(())".to_string()),
        1 => Ok(format!("c_str({})", args[0])),
        2 => {
            if let Some(pattern) = string_literal_value(&args[1]) {
                return lower_format_value(&args[0], &args[1], &pattern);
            }
            if let Some(decimals) = integer_literal_value(&args[1]) {
                return lower_number_decimals(&args[0], decimals, "");
            }
            Err(LowerError::Open(
                "CStr/ToText with a non-literal format argument has no closed-grammar validation"
                    .to_string(),
            ))
        }
        3 => {
            let Some(decimals) = integer_literal_value(&args[1]) else {
                return Err(LowerError::Open(
                    "CStr/ToText decimal-count argument is not a literal integer".to_string(),
                ));
            };
            let Some(separator) = string_literal_value(&args[2]) else {
                return Err(LowerError::Open(
                    "CStr/ToText thousands-separator argument is not a literal string".to_string(),
                ));
            };
            lower_number_decimals(&args[0], decimals, &separator)
        }
        _ => Err(LowerError::Open(
            "CStr/ToText takes at most three arguments".to_string(),
        )),
    }
}

fn lower_format_value(value: &str, literal: &str, pattern: &str) -> Result<String, LowerError> {
    // Crystal's lone `#` is the optional integer-digit placeholder. The closed
    // grammar's `0` is the integer form (no grouping, no decimals); the
    // optional-digit nuance only differs for a zero value, which the field's
    // own zero presentation owns. Any other pattern validates verbatim.
    let (effective, literal) = if pattern == "#" {
        ("0", "\"0\"")
    } else {
        (pattern, literal)
    };
    match rpt_core::format::infer_format_kind(effective) {
        Some(_) => Ok(format!("format_value({value}, {literal})")),
        None => Err(LowerError::Open(format!(
            "CStr/ToText format pattern {pattern:?} is outside the closed token grammar"
        ))),
    }
}

/// The numeric `ToText(value, decimals[, thousands_separator])` form: the
/// source carries no pattern, only the decimal count and the separator, so the
/// composed pattern invents nothing (`0` / `0.00` / `#,##0.00`).
fn lower_number_decimals(
    value: &str,
    decimals: i64,
    separator: &str,
) -> Result<String, LowerError> {
    if !(0..=10).contains(&decimals) {
        return Err(LowerError::Open(format!(
            "CStr/ToText decimal count {decimals} is outside 0..=10"
        )));
    }
    let grouping = match separator {
        "" => None,
        "," => Some(','),
        "." => Some('.'),
        other => {
            return Err(LowerError::Open(format!(
                "CStr/ToText thousands separator {other:?} has no token"
            )));
        }
    };
    let mut pattern = match grouping {
        Some(separator) => format!("#{separator}##0"),
        None => "0".to_string(),
    };
    if decimals > 0 {
        // The pattern grammar needs distinct separators: a dot grouping uses
        // the comma decimal (the source's locale convention).
        pattern.push(if grouping == Some('.') { ',' } else { '.' });
        for _ in 0..decimals {
            pattern.push('0');
        }
    }
    if rpt_core::check_format_pattern(rpt_core::FormatKind::Number, &pattern).is_err() {
        return Err(LowerError::Open(format!(
            "CStr/ToText numeric format {pattern:?} is outside the closed token grammar"
        )));
    }
    Ok(format!("format_value({value}, \"{pattern}\")"))
}

/// The value of a lowered Rhai string literal (`"…"`), or `None` when the
/// argument is not a literal (a field/expression) or carries an escape the
/// pattern grammar cannot represent.
fn string_literal_value(lowered: &str) -> Option<String> {
    let inner = lowered.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn integer_literal_value(lowered: &str) -> Option<i64> {
    lowered.parse::<i64>().ok()
}

/// VB `Switch(c1, v1, c2, v2, …, true, default)` → an if chain.
fn switch_chain(args: &[String]) -> Result<String, LowerError> {
    if args.len() < 2 || !args.len().is_multiple_of(2) {
        return Err(LowerError::Open(
            "Switch needs condition/value pairs".to_string(),
        ));
    }
    let mut out = "()".to_string();
    let mut index = args.len() / 2 - 1;
    while index > 0 {
        let condition = &args[index * 2];
        let value = &args[index * 2 + 1];
        out = format!("if ({condition}) {{ {value} }} else {{ {out} }}");
        index -= 1;
    }
    Ok(format!(
        "if ({}) {{ {} }} else {{ {out} }}",
        args[0], args[1]
    ))
}

/// BCL `Math` (ring 2, docs/EXPRESSIONS.md §2.4): the aliased members lower
/// onto the engine; any other member is a ring-2 hole (Open).
fn math_call(member: &str, args: &[String]) -> Result<String, LowerError> {
    let first = || args.first().cloned().unwrap_or_else(|| "()".to_string());
    Ok(match member.to_ascii_lowercase().as_str() {
        "abs" => format!("abs({})", first()),
        "sqrt" => format!("sqrt({})", first()),
        "exp" => format!("exp({})", first()),
        "floor" => format!("floor({})", first()),
        "ceiling" => format!("ceiling({})", first()),
        "truncate" => format!("c_int({})", first()),
        "sign" => format!("sign({})", first()),
        "sin" => format!("sin({})", first()),
        "cos" => format!("cos({})", first()),
        "tan" => format!("tan({})", first()),
        "round" => match args.len() {
            1 => format!("round({})", args[0]),
            2 => format!("round({}, {})", args[0], args[1]),
            _ => {
                return Err(LowerError::Open(
                    "Math.Round takes one or two arguments".into(),
                ));
            }
        },
        "pow" => {
            if args.len() != 2 {
                return Err(LowerError::Open("Math.Pow takes two arguments".into()));
            }
            format!("({}) ** ({})", args[0], args[1])
        }
        "min" => match args.len() {
            1 => format!("min({}, 0)", args[0]),
            2 => format!("min({}, {})", args[0], args[1]),
            _ => {
                return Err(LowerError::Open(
                    "Math.Min takes one or two arguments".into(),
                ));
            }
        },
        "max" => match args.len() {
            1 => format!("max({}, 0)", args[0]),
            2 => format!("max({}, {})", args[0], args[1]),
            _ => {
                return Err(LowerError::Open(
                    "Math.Max takes one or two arguments".into(),
                ));
            }
        },
        "log" => match args.len() {
            1 => format!("log({})", args[0]),
            2 => format!("log({}, {})", args[0], args[1]),
            _ => {
                return Err(LowerError::Open(
                    "Math.Log takes one or two arguments".into(),
                ));
            }
        },
        _ => return Err(LowerError::Open(format!("Math.{member} has no alias yet"))),
    })
}
