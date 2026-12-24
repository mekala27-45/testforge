//! Branch condition parsing, evaluation, and solving.
//!
//! Conditions read like `member == true && items.length >= 10` or
//! `percent > 100 || code == null`. The solver turns a condition into
//! concrete inputs that take the branch and inputs that avoid it, by
//! converting to disjunctive normal form and collecting per parameter
//! constraints from each term. A branch no valid input can take is
//! reported as unsatisfiable with the conflicting constraints named,
//! which is usually a dead branch or a spec mistake worth seeing.

use crate::model::{fmt_num, round2, Param, ParamType, Spec, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    pub fn text(&self) -> &'static str {
        match self {
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
        }
    }

    pub fn flipped(&self) -> Op {
        match self {
            Op::Eq => Op::Ne,
            Op::Ne => Op::Eq,
            Op::Lt => Op::Ge,
            Op::Le => Op::Gt,
            Op::Gt => Op::Le,
            Op::Ge => Op::Lt,
        }
    }

    /// The nearest operator a careless edit produces. Mutation hints
    /// use this to ask whether a case pins the boundary down.
    pub fn mutated(&self) -> Op {
        match self {
            Op::Eq => Op::Ne,
            Op::Ne => Op::Eq,
            Op::Lt => Op::Le,
            Op::Le => Op::Lt,
            Op::Gt => Op::Ge,
            Op::Ge => Op::Gt,
        }
    }

    pub fn apply_f64(&self, left: f64, right: f64) -> bool {
        match self {
            Op::Eq => (left - right).abs() < 1e-9,
            Op::Ne => (left - right).abs() >= 1e-9,
            Op::Lt => left < right,
            Op::Le => left <= right,
            Op::Gt => left > right,
            Op::Ge => left >= right,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cmp {
    pub param: String,
    pub length: bool,
    pub op: Op,
    pub literal: Value,
}

impl Cmp {
    pub fn text(&self) -> String {
        let field = if self.length { ".length" } else { "" };
        format!(
            "{}{} {} {}",
            self.param,
            field,
            self.op.text(),
            self.literal.display()
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Cmp(Cmp),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
}

impl Expr {
    pub fn text(&self) -> String {
        match self {
            Expr::Cmp(c) => c.text(),
            Expr::And(a, b) => format!("({} && {})", a.text(), b.text()),
            Expr::Or(a, b) => format!("({} || {})", a.text(), b.text()),
            Expr::Not(inner) => format!("!{}", inner.text()),
        }
    }

    pub fn comparisons(&self) -> Vec<&Cmp> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a Cmp>) {
        match self {
            Expr::Cmp(c) => out.push(c),
            Expr::And(a, b) | Expr::Or(a, b) => {
                a.collect(out);
                b.collect(out);
            }
            Expr::Not(inner) => inner.collect(out),
        }
    }
}

// ---------- parsing ----------

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    Number(f64, bool),
    Str(String),
    Bool(bool),
    Null,
    Op(Op),
    And,
    Or,
    Not,
    LParen,
    RParen,
    Dot,
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            '.' => {
                out.push(Token::Dot);
                i += 1;
            }
            '&' => {
                if text[i..].starts_with("&&") {
                    out.push(Token::And);
                    i += 2;
                } else {
                    return Err("single & is not supported, use &&".to_string());
                }
            }
            '|' => {
                if text[i..].starts_with("||") {
                    out.push(Token::Or);
                    i += 2;
                } else {
                    return Err("single | is not supported, use ||".to_string());
                }
            }
            '!' => {
                if text[i..].starts_with("!=") {
                    out.push(Token::Op(Op::Ne));
                    i += 2;
                } else {
                    out.push(Token::Not);
                    i += 1;
                }
            }
            '=' => {
                if text[i..].starts_with("==") {
                    out.push(Token::Op(Op::Eq));
                    i += 2;
                } else {
                    return Err("single = is not a comparison, use ==".to_string());
                }
            }
            '<' => {
                if text[i..].starts_with("<=") {
                    out.push(Token::Op(Op::Le));
                    i += 2;
                } else {
                    out.push(Token::Op(Op::Lt));
                    i += 1;
                }
            }
            '>' => {
                if text[i..].starts_with(">=") {
                    out.push(Token::Op(Op::Ge));
                    i += 2;
                } else {
                    out.push(Token::Op(Op::Gt));
                    i += 1;
                }
            }
            '"' | '\'' => {
                let quote = c;
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] as char != quote {
                    j += 1;
                }
                if j >= bytes.len() {
                    return Err("unterminated string in condition".to_string());
                }
                out.push(Token::Str(text[start..j].to_string()));
                i = j + 1;
            }
            '-' | '0'..='9' => {
                let start = i;
                if c == '-' {
                    i += 1;
                }
                let mut is_float = false;
                while i < bytes.len()
                    && ((bytes[i] as char).is_ascii_digit() || bytes[i] == b'.')
                {
                    if bytes[i] == b'.' {
                        if is_float {
                            break;
                        }
                        is_float = true;
                    }
                    i += 1;
                }
                let raw = &text[start..i];
                let value: f64 = raw
                    .parse()
                    .map_err(|_| format!("invalid number {} in condition", raw))?;
                out.push(Token::Number(value, is_float));
            }
            _ if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < bytes.len()
                    && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_')
                {
                    i += 1;
                }
                let word = &text[start..i];
                match word {
                    "true" => out.push(Token::Bool(true)),
                    "false" => out.push(Token::Bool(false)),
                    "null" | "none" | "None" => out.push(Token::Null),
                    "and" => out.push(Token::And),
                    "or" => out.push(Token::Or),
                    "not" => out.push(Token::Not),
                    _ => out.push(Token::Ident(word.to_string())),
                }
            }
            _ => return Err(format!("unexpected character {} in condition", c)),
        }
    }
    Ok(out)
}

struct CondParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl CondParser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn expr(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        while self.peek() == Some(&Token::Or) {
            self.next();
            let right = self.term()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.factor()?;
        while self.peek() == Some(&Token::And) {
            self.next();
            let right = self.factor()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn factor(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Not) => Ok(Expr::Not(Box::new(self.factor()?))),
            Some(Token::LParen) => {
                let inner = self.expr()?;
                if self.next() != Some(Token::RParen) {
                    return Err("missing closing parenthesis in condition".to_string());
                }
                Ok(inner)
            }
            Some(Token::Ident(name)) => {
                let mut length = false;
                if self.peek() == Some(&Token::Dot) {
                    self.next();
                    match self.next() {
                        Some(Token::Ident(field)) if field == "length" || field == "len" => {
                            length = true;
                        }
                        _ => return Err("only .length is supported after a param".to_string()),
                    }
                }
                match self.next() {
                    Some(Token::Op(op)) => {
                        let literal = self.literal()?;
                        Ok(Expr::Cmp(Cmp {
                            param: name,
                            length,
                            op,
                            literal,
                        }))
                    }
                    other => {
                        if length {
                            return Err(format!("{}.length needs a comparison", name));
                        }
                        // A bare bool param reads as param == true.
                        if let Some(token) = other {
                            self.pos -= 1;
                            let _ = token;
                        }
                        Ok(Expr::Cmp(Cmp {
                            param: name,
                            length: false,
                            op: Op::Eq,
                            literal: Value::Bool(true),
                        }))
                    }
                }
            }
            _ => Err("condition must start with a param name".to_string()),
        }
    }

    fn literal(&mut self) -> Result<Value, String> {
        match self.next() {
            Some(Token::Number(v, is_float)) => {
                if is_float {
                    Ok(Value::Float(v))
                } else {
                    Ok(Value::Int(v as i64))
                }
            }
            Some(Token::Str(s)) => Ok(Value::Str(s)),
            Some(Token::Bool(b)) => Ok(Value::Bool(b)),
            Some(Token::Null) => Ok(Value::Null),
            _ => Err("comparison needs a literal value on the right".to_string()),
        }
    }
}

pub fn parse_condition(text: &str, params: &[Param]) -> Result<Expr, String> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return Err("condition is empty".to_string());
    }
    let mut parser = CondParser { tokens, pos: 0 };
    let expr = parser.expr()?;
    if parser.pos != parser.tokens.len() {
        return Err("trailing tokens in condition".to_string());
    }
    for cmp in expr.comparisons() {
        let param = params
            .iter()
            .find(|p| p.name == cmp.param)
            .ok_or_else(|| format!("unknown param {} in condition", cmp.param))?;
        if cmp.length && !param.has_length() {
            return Err(format!("param {} has no length", cmp.param));
        }
        check_literal(param, cmp)?;
    }
    Ok(expr)
}

fn check_literal(param: &Param, cmp: &Cmp) -> Result<(), String> {
    if cmp.length {
        return match cmp.literal.as_f64() {
            Some(v) if v >= 0.0 => Ok(()),
            _ => Err(format!("{}.length compares against a count", cmp.param)),
        };
    }
    match (&cmp.literal, param.ty) {
        (Value::Null, _) => {
            if matches!(cmp.op, Op::Eq | Op::Ne) {
                Ok(())
            } else {
                Err(format!("{} compares null with {}", cmp.param, cmp.op.text()))
            }
        }
        (Value::Int(_), ParamType::Int | ParamType::Float) => Ok(()),
        (Value::Float(_), ParamType::Float) => Ok(()),
        (Value::Float(_), ParamType::Int) => Err(format!(
            "param {} is int but condition uses a float literal",
            cmp.param
        )),
        (Value::Bool(_), ParamType::Bool) => {
            if matches!(cmp.op, Op::Eq | Op::Ne) {
                Ok(())
            } else {
                Err(format!("bool param {} only supports == and !=", cmp.param))
            }
        }
        (Value::Str(_), ParamType::Str | ParamType::Enum) => {
            if matches!(cmp.op, Op::Eq | Op::Ne) {
                Ok(())
            } else {
                Err(format!(
                    "string param {} only supports == and !=",
                    cmp.param
                ))
            }
        }
        _ => Err(format!(
            "literal {} does not fit param {} of type {}",
            cmp.literal.display(),
            cmp.param,
            param.ty.name()
        )),
    }
}

// ---------- evaluation ----------

/// Evaluate against concrete inputs. None when an input is missing or
/// null where the comparison needs a value, mirroring how the real
/// function would fail before the branch could decide anything.
pub fn evaluate(expr: &Expr, inputs: &[(String, Value)]) -> Option<bool> {
    match expr {
        Expr::Cmp(cmp) => {
            let value = inputs
                .iter()
                .find(|(name, _)| name == &cmp.param)
                .map(|(_, v)| v)?;
            eval_cmp(cmp, value)
        }
        Expr::And(a, b) => match (evaluate(a, inputs), evaluate(b, inputs)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        },
        Expr::Or(a, b) => match (evaluate(a, inputs), evaluate(b, inputs)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        },
        Expr::Not(inner) => evaluate(inner, inputs).map(|v| !v),
    }
}

fn eval_cmp(cmp: &Cmp, value: &Value) -> Option<bool> {
    if cmp.length {
        let len = value.length()? as f64;
        let target = cmp.literal.as_f64()?;
        return Some(cmp.op.apply_f64(len, target));
    }
    match (&cmp.literal, value) {
        (Value::Null, Value::Null) => Some(cmp.op == Op::Eq),
        (Value::Null, Value::Missing) => None,
        (Value::Null, _) => Some(cmp.op == Op::Ne),
        (_, Value::Null) | (_, Value::Missing) => None,
        (Value::Bool(want), Value::Bool(got)) => {
            Some(if cmp.op == Op::Eq { want == got } else { want != got })
        }
        (Value::Str(want), Value::Str(got)) => {
            Some(if cmp.op == Op::Eq { want == got } else { want != got })
        }
        _ => {
            let left = value.as_f64()?;
            let right = cmp.literal.as_f64()?;
            Some(cmp.op.apply_f64(left, right))
        }
    }
}

// ---------- solving ----------

#[derive(Debug, Clone)]
struct Literal {
    cmp: Cmp,
    positive: bool,
}

fn to_dnf(expr: &Expr, positive: bool, cap: usize) -> Vec<Vec<Literal>> {
    match expr {
        Expr::Cmp(cmp) => vec![vec![Literal {
            cmp: cmp.clone(),
            positive,
        }]],
        Expr::Not(inner) => to_dnf(inner, !positive, cap),
        Expr::And(a, b) => {
            if positive {
                cross(to_dnf(a, true, cap), to_dnf(b, true, cap), cap)
            } else {
                let mut out = to_dnf(a, false, cap);
                out.extend(to_dnf(b, false, cap));
                out.truncate(cap);
                out
            }
        }
        Expr::Or(a, b) => {
            if positive {
                let mut out = to_dnf(a, true, cap);
                out.extend(to_dnf(b, true, cap));
                out.truncate(cap);
                out
            } else {
                cross(to_dnf(a, false, cap), to_dnf(b, false, cap), cap)
            }
        }
    }
}

fn cross(a: Vec<Vec<Literal>>, b: Vec<Vec<Literal>>, cap: usize) -> Vec<Vec<Literal>> {
    let mut out = Vec::new();
    for left in &a {
        for right in &b {
            let mut term = left.clone();
            term.extend(right.iter().cloned());
            out.push(term);
            if out.len() >= cap {
                return out;
            }
        }
    }
    out
}

#[derive(Default, Clone)]
struct Constraint {
    eq: Option<Value>,
    neq: Vec<Value>,
    lo: Option<(f64, bool)>,
    hi: Option<(f64, bool)>,
    len_eq: Option<usize>,
    len_neq: Vec<usize>,
    len_lo: Option<(usize, bool)>,
    len_hi: Option<(usize, bool)>,
    want_null: bool,
    forbid_null: bool,
}

impl Constraint {
    fn add(&mut self, cmp: &Cmp, positive: bool) {
        let op = if positive { cmp.op } else { cmp.op.flipped() };
        if cmp.length {
            let target = cmp.literal.as_f64().unwrap_or(0.0);
            let t = target.round().max(0.0) as usize;
            match op {
                Op::Eq => self.len_eq = Some(t),
                Op::Ne => self.len_neq.push(t),
                Op::Gt => self.tighten_len_lo(t, false),
                Op::Ge => self.tighten_len_lo(t, true),
                Op::Lt => self.tighten_len_hi(t, false),
                Op::Le => self.tighten_len_hi(t, true),
            }
            self.forbid_null = true;
            return;
        }
        match &cmp.literal {
            Value::Null => match op {
                Op::Eq => self.want_null = true,
                _ => self.forbid_null = true,
            },
            Value::Int(_) | Value::Float(_) => {
                let target = cmp.literal.as_f64().unwrap_or(0.0);
                match op {
                    Op::Eq => self.eq = Some(cmp.literal.clone()),
                    Op::Ne => self.neq.push(cmp.literal.clone()),
                    Op::Gt => self.tighten_lo(target, false),
                    Op::Ge => self.tighten_lo(target, true),
                    Op::Lt => self.tighten_hi(target, false),
                    Op::Le => self.tighten_hi(target, true),
                }
                self.forbid_null = true;
            }
            Value::Bool(_) | Value::Str(_) => match op {
                Op::Eq => self.eq = Some(cmp.literal.clone()),
                _ => self.neq.push(cmp.literal.clone()),
            },
            _ => {}
        }
    }

    fn tighten_lo(&mut self, value: f64, inclusive: bool) {
        let replace = match self.lo {
            None => true,
            Some((current, current_inc)) => {
                value > current || (value == current && current_inc && !inclusive)
            }
        };
        if replace {
            self.lo = Some((value, inclusive));
        }
    }

    fn tighten_hi(&mut self, value: f64, inclusive: bool) {
        let replace = match self.hi {
            None => true,
            Some((current, current_inc)) => {
                value < current || (value == current && current_inc && !inclusive)
            }
        };
        if replace {
            self.hi = Some((value, inclusive));
        }
    }

    fn tighten_len_lo(&mut self, value: usize, inclusive: bool) {
        let replace = match self.len_lo {
            None => true,
            Some((current, current_inc)) => {
                value > current || (value == current && current_inc && !inclusive)
            }
        };
        if replace {
            self.len_lo = Some((value, inclusive));
        }
    }

    fn tighten_len_hi(&mut self, value: usize, inclusive: bool) {
        let replace = match self.len_hi {
            None => true,
            Some((current, current_inc)) => {
                value < current || (value == current && current_inc && !inclusive)
            }
        };
        if replace {
            self.len_hi = Some((value, inclusive));
        }
    }

    fn describe(&self, param: &Param) -> String {
        let mut parts = Vec::new();
        if self.want_null {
            parts.push(format!("{} == null", param.name));
        }
        if let Some(eq) = &self.eq {
            parts.push(format!("{} == {}", param.name, eq.display()));
        }
        if let Some((lo, inc)) = self.lo {
            parts.push(format!(
                "{} {} {}",
                param.name,
                if inc { ">=" } else { ">" },
                fmt_num(lo)
            ));
        }
        if let Some((hi, inc)) = self.hi {
            parts.push(format!(
                "{} {} {}",
                param.name,
                if inc { "<=" } else { "<" },
                fmt_num(hi)
            ));
        }
        if let Some(len) = self.len_eq {
            parts.push(format!("{}.length == {}", param.name, len));
        }
        if let Some((lo, inc)) = self.len_lo {
            parts.push(format!(
                "{}.length {} {}",
                param.name,
                if inc { ">=" } else { ">" },
                lo
            ));
        }
        if let Some((hi, inc)) = self.len_hi {
            parts.push(format!(
                "{}.length {} {}",
                param.name,
                if inc { "<=" } else { "<" },
                hi
            ));
        }
        parts.join(" and ")
    }
}

pub enum SolveResult {
    Solved(Vec<(String, Value)>),
    Unsatisfiable(String),
}

/// Find inputs that make the condition come out as `want`. Params the
/// condition does not mention keep nominal values.
pub fn solve(spec: &Spec, expr: &Expr, want: bool) -> SolveResult {
    let terms = to_dnf(expr, want, 32);
    let mut reasons: Vec<String> = Vec::new();
    for term in &terms {
        match solve_term(spec, term) {
            Ok(inputs) => {
                if evaluate(expr, &inputs) == Some(want) {
                    return SolveResult::Solved(inputs);
                }
                reasons.push("candidate inputs did not decide the condition".to_string());
            }
            Err(reason) => reasons.push(reason),
        }
    }
    reasons.dedup();
    SolveResult::Unsatisfiable(reasons.join("; "))
}

fn solve_term(spec: &Spec, term: &[Literal]) -> Result<Vec<(String, Value)>, String> {
    let mut constraints: Vec<(String, Constraint)> = Vec::new();
    for literal in term {
        let entry = constraints
            .iter_mut()
            .find(|(name, _)| name == &literal.cmp.param);
        match entry {
            Some((_, constraint)) => constraint.add(&literal.cmp, literal.positive),
            None => {
                let mut constraint = Constraint::default();
                constraint.add(&literal.cmp, literal.positive);
                constraints.push((literal.cmp.param.clone(), constraint));
            }
        }
    }

    let mut inputs = spec.nominal_inputs();
    for (name, constraint) in &constraints {
        let param = spec
            .param(name)
            .ok_or_else(|| format!("unknown param {}", name))?;
        let value = pick_value(param, constraint).ok_or_else(|| {
            format!(
                "no value satisfies {}",
                constraint.describe(param)
            )
        })?;
        if let Some(slot) = inputs.iter_mut().find(|(n, _)| n == name) {
            slot.1 = value;
        }
    }
    Ok(inputs)
}

fn pick_value(param: &Param, c: &Constraint) -> Option<Value> {
    if c.want_null {
        if c.forbid_null || c.eq.is_some() {
            return None;
        }
        if !param.nullable {
            return None;
        }
        return Some(Value::Null);
    }
    if let Some(eq) = &c.eq {
        if c.neq.contains(eq) {
            return None;
        }
        if let Some(v) = eq.as_f64() {
            if !within(v, c.lo, c.hi) {
                return None;
            }
        }
        if param.ty == ParamType::Enum {
            if let Value::Str(s) = eq {
                if !param.values.contains(s) {
                    return None;
                }
            }
        }
        if let Some(len) = eq.length() {
            if !length_within(len, c) {
                return None;
            }
        }
        return Some(eq.clone());
    }

    match param.ty {
        ParamType::Int | ParamType::Float => {
            let step = param.step();
            let nominal = param.nominal().as_f64().unwrap_or(0.0);
            let mut candidate = nominal;
            if let Some((lo, inc)) = c.lo {
                let floor = if inc { lo } else { lo + step };
                if candidate < floor {
                    candidate = floor;
                }
            }
            if let Some((hi, inc)) = c.hi {
                let ceil = if inc { hi } else { hi - step };
                if candidate > ceil {
                    candidate = ceil;
                }
            }
            for _ in 0..8 {
                if within(candidate, c.lo, c.hi)
                    && !c
                        .neq
                        .iter()
                        .any(|n| n.as_f64().map(|v| (v - candidate).abs() < 1e-9).unwrap_or(false))
                {
                    return Some(number_value(param, candidate));
                }
                candidate += step;
            }
            None
        }
        ParamType::Bool => {
            for candidate in [true, false] {
                if !c.neq.contains(&Value::Bool(candidate)) {
                    return Some(Value::Bool(candidate));
                }
            }
            None
        }
        ParamType::Enum => {
            for value in &param.values {
                if !c.neq.contains(&Value::Str(value.clone())) {
                    return Some(Value::Str(value.clone()));
                }
            }
            None
        }
        ParamType::Str | ParamType::Array => {
            let len = pick_length(param, c)?;
            let value = sized_value(param, len);
            if c.neq.contains(&value) {
                let alt = sized_value(param, len + 1);
                if length_within(len + 1, c) && !c.neq.contains(&alt) {
                    return Some(alt);
                }
                return None;
            }
            Some(value)
        }
    }
}

fn within(v: f64, lo: Option<(f64, bool)>, hi: Option<(f64, bool)>) -> bool {
    if let Some((bound, inc)) = lo {
        if v < bound || (!inc && (v - bound).abs() < 1e-9) {
            return false;
        }
    }
    if let Some((bound, inc)) = hi {
        if v > bound || (!inc && (v - bound).abs() < 1e-9) {
            return false;
        }
    }
    true
}

fn length_within(len: usize, c: &Constraint) -> bool {
    if let Some(eq) = c.len_eq {
        if len != eq {
            return false;
        }
    }
    if c.len_neq.contains(&len) {
        return false;
    }
    if let Some((bound, inc)) = c.len_lo {
        if len < bound || (!inc && len == bound) {
            return false;
        }
    }
    if let Some((bound, inc)) = c.len_hi {
        if len > bound || (!inc && len == bound) {
            return false;
        }
    }
    true
}

fn pick_length(param: &Param, c: &Constraint) -> Option<usize> {
    if let Some(eq) = c.len_eq {
        return if length_within(eq, c) { Some(eq) } else { None };
    }
    let nominal = param.nominal().length().unwrap_or(0);
    let mut candidates = vec![nominal];
    if let Some((lo, inc)) = c.len_lo {
        candidates.push(if inc { lo } else { lo + 1 });
    }
    if let Some((hi, inc)) = c.len_hi {
        candidates.push(if inc { hi } else { hi.saturating_sub(1) });
    }
    candidates.push(0);
    candidates.push(1);
    for candidate in candidates {
        if length_within(candidate, c) {
            return Some(candidate);
        }
    }
    None
}

pub fn sized_value(param: &Param, len: usize) -> Value {
    match param.ty {
        ParamType::Str => Value::Str(param.string_of_length(len)),
        ParamType::Array => {
            let elem = param
                .element
                .as_ref()
                .map(|e| e.nominal())
                .unwrap_or(Value::Int(1));
            let items: Vec<Value> = (0..len)
                .map(|i| match &elem {
                    Value::Int(v) => Value::Int(v + i as i64),
                    Value::Float(v) => Value::Float(round2(v + i as f64)),
                    other => other.clone(),
                })
                .collect();
            Value::Arr(items)
        }
        _ => param.nominal(),
    }
}

pub fn number_value(param: &Param, v: f64) -> Value {
    match param.ty {
        ParamType::Int => Value::Int(v.round() as i64),
        _ => Value::Float(round2(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::parse_spec;
    use crate::sample::DISCOUNT_SPEC;

    fn spec() -> Spec {
        parse_spec(DISCOUNT_SPEC).unwrap()
    }

    #[test]
    fn parses_precedence_and_parentheses() {
        let spec = spec();
        let expr = parse_condition(
            "member == true || percent > 50 && price < 10",
            &spec.params,
        )
        .unwrap();
        assert!(matches!(expr, Expr::Or(_, _)));
        let expr = parse_condition(
            "(member == true || percent > 50) && price < 10",
            &spec.params,
        )
        .unwrap();
        assert!(matches!(expr, Expr::And(_, _)));
    }

    #[test]
    fn bare_bool_and_not() {
        let spec = spec();
        let expr = parse_condition("!member", &spec.params).unwrap();
        let mut inputs = spec.nominal_inputs();
        assert_eq!(evaluate(&expr, &inputs), Some(false));
        inputs
            .iter_mut()
            .find(|(name, _)| name == "member")
            .unwrap()
            .1 = Value::Bool(false);
        assert_eq!(evaluate(&expr, &inputs), Some(true));
    }

    #[test]
    fn rejects_unknown_param_and_bad_literal() {
        let spec = spec();
        assert!(parse_condition("nope > 1", &spec.params).is_err());
        assert!(parse_condition("percent > 1.5", &spec.params).is_err());
        assert!(parse_condition("member > true", &spec.params).is_err());
        assert!(parse_condition("price.length > 1", &spec.params).is_err());
    }

    #[test]
    fn null_comparison_evaluates() {
        let spec = spec();
        let expr = parse_condition("code == null", &spec.params).unwrap();
        let mut inputs = spec.nominal_inputs();
        assert_eq!(evaluate(&expr, &inputs), Some(false));
        inputs
            .iter_mut()
            .find(|(name, _)| name == "code")
            .unwrap()
            .1 = Value::Null;
        assert_eq!(evaluate(&expr, &inputs), Some(true));
    }

    #[test]
    fn unsatisfiable_range_names_conflict() {
        let spec = spec();
        let expr = parse_condition("percent > 80 && percent < 20", &spec.params).unwrap();
        match solve(&spec, &expr, true) {
            SolveResult::Unsatisfiable(reason) => {
                assert!(reason.contains("percent"), "{}", reason)
            }
            SolveResult::Solved(_) => panic!("must not solve"),
        }
    }
}
