//! Function specification model and validation.
//!
//! A spec names one function, its parameters with types and
//! constraints, its branches, its declared errors, and the invariants
//! a result must keep. Validation collects every problem at once and
//! refuses the spec instead of guessing, because a test plan built on
//! a half read spec gives false confidence.

use crate::cond::{parse_condition, Expr};
use crate::json::{format_float, Json};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Missing,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Value>),
}

impl Value {
    pub fn to_json(&self) -> Json {
        match self {
            Value::Null | Value::Missing => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(i) => Json::Int(*i),
            Value::Float(f) => Json::Float(*f),
            Value::Str(s) => Json::Str(s.clone()),
            Value::Arr(items) => Json::Arr(items.iter().map(|v| v.to_json()).collect()),
        }
    }

    /// Short stable signature used for case deduplication.
    pub fn signature(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Missing => "missing".to_string(),
            Value::Bool(b) => format!("bool:{}", b),
            Value::Int(i) => format!("int:{}", i),
            Value::Float(f) => format!("float:{}", format_float(*f)),
            Value::Str(s) => format!("str:{}:{}", s.len(), s),
            Value::Arr(items) => {
                let inner: Vec<String> = items.iter().map(|v| v.signature()).collect();
                format!("arr:[{}]", inner.join(","))
            }
        }
    }

    pub fn display(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Missing => "(missing)".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_float(*f),
            Value::Str(s) => {
                if s.chars().count() > 24 {
                    let head: String = s.chars().take(21).collect();
                    format!("\"{}...\" ({} chars)", head, s.chars().count())
                } else {
                    format!("\"{}\"", s)
                }
            }
            Value::Arr(items) => {
                if items.len() > 6 {
                    format!("[{} items]", items.len())
                } else {
                    let inner: Vec<String> = items.iter().map(|v| v.display()).collect();
                    format!("[{}]", inner.join(", "))
                }
            }
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn length(&self) -> Option<usize> {
        match self {
            Value::Str(s) => Some(s.chars().count()),
            Value::Arr(items) => Some(items.len()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    Int,
    Float,
    Str,
    Bool,
    Enum,
    Array,
}

impl ParamType {
    pub fn name(&self) -> &'static str {
        match self {
            ParamType::Int => "int",
            ParamType::Float => "float",
            ParamType::Str => "string",
            ParamType::Bool => "bool",
            ParamType::Enum => "enum",
            ParamType::Array => "array",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: ParamType,
    pub nullable: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub pattern: Option<String>,
    pub values: Vec<String>,
    pub element: Option<Box<Param>>,
}

impl Param {
    pub fn is_numeric(&self) -> bool {
        matches!(self.ty, ParamType::Int | ParamType::Float)
    }

    pub fn has_length(&self) -> bool {
        matches!(self.ty, ParamType::Str | ParamType::Array)
    }

    /// Smallest meaningful step across a boundary.
    pub fn step(&self) -> f64 {
        match self.ty {
            ParamType::Int => 1.0,
            ParamType::Float => {
                let range = match (self.min, self.max) {
                    (Some(lo), Some(hi)) => (hi - lo).abs(),
                    _ => 1.0,
                };
                if range > 1.0 {
                    0.01
                } else if range > 0.0 {
                    range / 100.0
                } else {
                    0.01
                }
            }
            _ => 1.0,
        }
    }

    /// A plain valid value in the middle of the allowed space.
    pub fn nominal(&self) -> Value {
        match self.ty {
            ParamType::Int => {
                let lo = self.min.unwrap_or(0.0);
                let hi = self.max.unwrap_or(lo + 100.0);
                Value::Int(((lo + hi) / 2.0).round() as i64)
            }
            ParamType::Float => {
                let lo = self.min.unwrap_or(0.0);
                let hi = self.max.unwrap_or(lo + 100.0);
                Value::Float(round2((lo + hi) / 2.0))
            }
            ParamType::Bool => Value::Bool(true),
            ParamType::Enum => Value::Str(
                self.values
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "value".to_string()),
            ),
            ParamType::Str => Value::Str(self.string_of_length(self.nominal_length())),
            ParamType::Array => {
                let elem = self
                    .element
                    .as_ref()
                    .map(|e| e.nominal())
                    .unwrap_or(Value::Int(1));
                let n = self.nominal_length();
                let items: Vec<Value> = (0..n)
                    .map(|i| match &elem {
                        Value::Int(v) => Value::Int(v + i as i64),
                        Value::Float(v) => Value::Float(round2(v + i as f64)),
                        other => other.clone(),
                    })
                    .collect();
                Value::Arr(items)
            }
        }
    }

    fn nominal_length(&self) -> usize {
        let lo = self.min_length.unwrap_or(0);
        let hi = self.max_length.unwrap_or(lo + 8);
        let want = match self.ty {
            ParamType::Array => 3,
            ParamType::Str if self.pattern.as_deref() == Some("email") => 16,
            _ => 6,
        };
        want.clamp(lo, hi.max(lo))
    }

    /// Build a string of an exact length that respects the pattern
    /// class when one is declared.
    pub fn string_of_length(&self, len: usize) -> String {
        if len == 0 {
            return String::new();
        }
        match self.pattern.as_deref() {
            Some("digits") => "7".repeat(len),
            Some("alpha") => "a".repeat(len),
            Some("email") => {
                if len >= 13 {
                    let domain = "@example.com";
                    let mut local = "user".to_string();
                    while local.len() < len - domain.len() {
                        local.push('x');
                    }
                    format!("{}{}", &local[..len - domain.len()], domain)
                } else if len >= 5 {
                    let local = "u".repeat(len - 4);
                    format!("{}@x.y", local)
                } else {
                    "a@b.c".chars().take(len).collect()
                }
            }
            Some("slug") => {
                let base = "my-slug";
                if len <= base.len() {
                    let mut value = base[..len].to_owned();
                    if value.ends_with('-') {
                        value.pop();
                        value.push('x');
                    }
                    value
                } else {
                    let mut s = base.to_string();
                    while s.len() < len {
                        s.push('x');
                    }
                    s
                }
            }
            _ => {
                let base = "sample";
                if len <= base.len() {
                    base.chars().take(len).collect()
                } else {
                    let mut s = base.to_string();
                    while s.len() < len {
                        s.push('x');
                    }
                    s
                }
            }
        }
    }

    /// Whether a value satisfies every declared constraint. Returns
    /// the first broken rule in plain words.
    pub fn violation(&self, value: &Value) -> Option<String> {
        match value {
            Value::Missing => return Some(format!("{} is missing", self.name)),
            Value::Null => {
                if self.nullable {
                    return None;
                }
                return Some(format!("{} must not be null", self.name));
            }
            _ => {}
        }
        match self.ty {
            ParamType::Int | ParamType::Float => {
                let v = value.as_f64()?;
                if let Some(lo) = self.min {
                    if v < lo {
                        return Some(format!("{} is below minimum {}", self.name, fmt_num(lo)));
                    }
                }
                if let Some(hi) = self.max {
                    if v > hi {
                        return Some(format!("{} is above maximum {}", self.name, fmt_num(hi)));
                    }
                }
                None
            }
            ParamType::Str => {
                let s = match value {
                    Value::Str(s) => s,
                    _ => return Some(format!("{} must be a string", self.name)),
                };
                let len = s.chars().count();
                if let Some(lo) = self.min_length {
                    if len < lo {
                        return Some(format!("{} is shorter than {} chars", self.name, lo));
                    }
                }
                if let Some(hi) = self.max_length {
                    if len > hi {
                        return Some(format!("{} is longer than {} chars", self.name, hi));
                    }
                }
                if let Some(pattern) = &self.pattern {
                    if !pattern_matches(pattern, s) {
                        return Some(format!("{} breaks pattern {}", self.name, pattern));
                    }
                }
                None
            }
            ParamType::Bool => match value {
                Value::Bool(_) => None,
                _ => Some(format!("{} must be a bool", self.name)),
            },
            ParamType::Enum => match value {
                Value::Str(s) if self.values.contains(s) => None,
                _ => Some(format!(
                    "{} must be one of {}",
                    self.name,
                    self.values.join(", ")
                )),
            },
            ParamType::Array => {
                let items = match value {
                    Value::Arr(items) => items,
                    _ => return Some(format!("{} must be an array", self.name)),
                };
                if let Some(lo) = self.min_length {
                    if items.len() < lo {
                        return Some(format!("{} has fewer than {} items", self.name, lo));
                    }
                }
                if let Some(hi) = self.max_length {
                    if items.len() > hi {
                        return Some(format!("{} has more than {} items", self.name, hi));
                    }
                }
                if let Some(elem) = &self.element {
                    for item in items {
                        if let Some(problem) = elem.violation(item) {
                            return Some(problem);
                        }
                    }
                }
                None
            }
        }
    }
}

pub fn pattern_matches(pattern: &str, s: &str) -> bool {
    match pattern {
        "digits" => !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()),
        "alpha" => !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()),
        "alphanumeric" => !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()),
        "slug" => {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && !s.starts_with('-')
                && !s.ends_with('-')
        }
        "email" => {
            let mut parts = s.split('@');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(local), Some(domain), None) => {
                    !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
                }
                _ => false,
            }
        }
        _ => true,
    }
}

pub const KNOWN_PATTERNS: [&str; 5] = ["digits", "alpha", "alphanumeric", "slug", "email"];

#[derive(Debug, Clone)]
pub struct Branch {
    pub name: String,
    pub when_text: String,
    pub when: Expr,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Spec {
    pub function: String,
    pub description: String,
    pub params: Vec<Param>,
    pub returns: String,
    pub branches: Vec<Branch>,
    pub errors: Vec<Branch>,
    pub invariants: Vec<String>,
}

impl Spec {
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name == name)
    }

    pub fn nominal_inputs(&self) -> Vec<(String, Value)> {
        self.params
            .iter()
            .map(|p| (p.name.clone(), p.nominal()))
            .collect()
    }
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn fmt_num(v: f64) -> String {
    if v == v.trunc() {
        format!("{}", v as i64)
    } else {
        format_float(v)
    }
}

const SPEC_KEYS: [&str; 7] = [
    "function",
    "description",
    "params",
    "returns",
    "branches",
    "errors",
    "invariants",
];

const PARAM_KEYS: [&str; 10] = [
    "name",
    "type",
    "nullable",
    "min",
    "max",
    "min_length",
    "max_length",
    "pattern",
    "values",
    "element",
];

/// Parse and validate a spec. Every problem is listed at once.
pub fn parse_spec(text: &str) -> Result<Spec, Vec<String>> {
    let root = crate::json::parse(text).map_err(|e| vec![format!("invalid JSON: {}", e)])?;
    let mut problems: Vec<String> = Vec::new();

    for key in root.keys() {
        if !SPEC_KEYS.contains(&key) {
            problems.push(format!("unknown spec key {}", key));
        }
    }

    let function = match root.get("function").and_then(|v| v.as_str()) {
        Some(name) if is_identifier(name) => name.to_string(),
        Some(name) => {
            problems.push(format!("function name {} is not an identifier", name));
            name.to_string()
        }
        None => {
            problems.push("spec needs a function name".to_string());
            String::new()
        }
    };

    let description = root
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let returns = match root.get("returns") {
        Some(Json::Str(s)) => s.clone(),
        Some(obj) => obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("value")
            .to_string(),
        None => "value".to_string(),
    };

    let mut params: Vec<Param> = Vec::new();
    match root.get("params").and_then(|v| v.as_arr()) {
        Some(items) => {
            if items.is_empty() {
                problems.push("spec needs at least one param".to_string());
            }
            for item in items {
                if let Some(param) = parse_param(item, &mut problems) {
                    if params.iter().any(|p: &Param| p.name == param.name) {
                        problems.push(format!("duplicate param {}", param.name));
                    } else {
                        params.push(param);
                    }
                }
            }
        }
        None => problems.push("spec needs a params array".to_string()),
    }

    let branches = parse_branches(root.get("branches"), "branch", &params, &mut problems);
    let errors = parse_branches(root.get("errors"), "error", &params, &mut problems);

    let mut invariants = Vec::new();
    if let Some(items) = root.get("invariants").and_then(|v| v.as_arr()) {
        for item in items {
            match item.as_str() {
                Some(s) if !s.trim().is_empty() => invariants.push(s.to_string()),
                _ => problems.push("invariant must be a non empty string".to_string()),
            }
        }
    }

    if problems.is_empty() {
        Ok(Spec {
            function,
            description,
            params,
            returns,
            branches,
            errors,
            invariants,
        })
    } else {
        Err(problems)
    }
}

fn parse_param(item: &Json, problems: &mut Vec<String>) -> Option<Param> {
    for key in item.keys() {
        if !PARAM_KEYS.contains(&key) {
            problems.push(format!("unknown param key {}", key));
        }
    }
    let name = match item.get("name").and_then(|v| v.as_str()) {
        Some(name) if is_identifier(name) => name.to_string(),
        _ => {
            problems.push("param needs an identifier name".to_string());
            return None;
        }
    };
    let ty = match item.get("type").and_then(|v| v.as_str()) {
        Some("int") => ParamType::Int,
        Some("float") => ParamType::Float,
        Some("string") => ParamType::Str,
        Some("bool") => ParamType::Bool,
        Some("enum") => ParamType::Enum,
        Some("array") => ParamType::Array,
        Some(other) => {
            problems.push(format!("param {} has unsupported type {}", name, other));
            return None;
        }
        None => {
            problems.push(format!("param {} needs a type", name));
            return None;
        }
    };

    let min = item.get("min").and_then(|v| v.as_f64());
    let max = item.get("max").and_then(|v| v.as_f64());
    if let (Some(lo), Some(hi)) = (min, max) {
        if lo > hi {
            problems.push(format!("param {} has min above max", name));
        }
    }
    if (min.is_some() || max.is_some()) && !matches!(ty, ParamType::Int | ParamType::Float) {
        problems.push(format!("param {} sets min or max on a non numeric type", name));
    }

    let min_length = item
        .get("min_length")
        .and_then(|v| v.as_i64())
        .map(|v| v.max(0) as usize);
    let max_length = item
        .get("max_length")
        .and_then(|v| v.as_i64())
        .map(|v| v.max(0) as usize);
    if let (Some(lo), Some(hi)) = (min_length, max_length) {
        if lo > hi {
            problems.push(format!("param {} has min_length above max_length", name));
        }
    }
    if (min_length.is_some() || max_length.is_some())
        && !matches!(ty, ParamType::Str | ParamType::Array)
    {
        problems.push(format!(
            "param {} sets length bounds on a type without length",
            name
        ));
    }

    let pattern = item
        .get("pattern")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(pattern) = &pattern {
        if ty != ParamType::Str {
            problems.push(format!("param {} sets pattern on a non string type", name));
        } else if !KNOWN_PATTERNS.contains(&pattern.as_str()) {
            problems.push(format!(
                "param {} has unknown pattern {}, known patterns are {}",
                name,
                pattern,
                KNOWN_PATTERNS.join(", ")
            ));
        }
    }

    let mut values = Vec::new();
    if ty == ParamType::Enum {
        match item.get("values").and_then(|v| v.as_arr()) {
            Some(items) if !items.is_empty() => {
                for v in items {
                    match v.as_str() {
                        Some(s) if !values.contains(&s.to_string()) => {
                            values.push(s.to_string())
                        }
                        Some(s) => problems.push(format!(
                            "param {} repeats enum value {}",
                            name, s
                        )),
                        None => problems
                            .push(format!("param {} enum values must be strings", name)),
                    }
                }
            }
            _ => problems.push(format!("param {} is enum but lists no values", name)),
        }
    }

    let element = if ty == ParamType::Array {
        match item.get("element") {
            Some(Json::Str(kind)) => {
                let elem_ty = match kind.as_str() {
                    "int" => Some(ParamType::Int),
                    "float" => Some(ParamType::Float),
                    "string" => Some(ParamType::Str),
                    "bool" => Some(ParamType::Bool),
                    _ => None,
                };
                match elem_ty {
                    Some(elem_ty) => Some(Box::new(Param {
                        name: format!("{}[]", name),
                        ty: elem_ty,
                        nullable: false,
                        min: None,
                        max: None,
                        min_length: None,
                        max_length: None,
                        pattern: None,
                        values: Vec::new(),
                        element: None,
                    })),
                    None => {
                        problems.push(format!(
                            "param {} has unsupported element type {}",
                            name, kind
                        ));
                        None
                    }
                }
            }
            _ => {
                problems.push(format!("param {} is array but names no element type", name));
                None
            }
        }
    } else {
        None
    };

    Some(Param {
        name,
        ty,
        nullable: item
            .get("nullable")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        min,
        max,
        min_length,
        max_length,
        pattern,
        values,
        element,
    })
}

fn parse_branches(
    node: Option<&Json>,
    kind: &str,
    params: &[Param],
    problems: &mut Vec<String>,
) -> Vec<Branch> {
    let mut out = Vec::new();
    let items = match node.and_then(|v| v.as_arr()) {
        Some(items) => items,
        None => return out,
    };
    for item in items {
        let name = match item.get("name").and_then(|v| v.as_str()) {
            Some(name) if !name.trim().is_empty() => name.to_string(),
            _ => {
                problems.push(format!("{} needs a name", kind));
                continue;
            }
        };
        if out.iter().any(|b: &Branch| b.name == name) {
            problems.push(format!("duplicate {} {}", kind, name));
            continue;
        }
        let when_text = match item.get("when").and_then(|v| v.as_str()) {
            Some(text) => text.to_string(),
            None => {
                problems.push(format!("{} {} needs a when condition", kind, name));
                continue;
            }
        };
        match parse_condition(&when_text, params) {
            Ok(expr) => out.push(Branch {
                name,
                when_text,
                when: expr,
                error: item
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
            }),
            Err(problem) => {
                problems.push(format!("{} {} condition refused: {}", kind, name, problem))
            }
        }
    }
    out
}

pub fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::SIGNUP_SPEC;

    #[test]
    fn pattern_classes() {
        assert!(pattern_matches("email", "user@example.com"));
        assert!(!pattern_matches("email", "not-an-email"));
        assert!(pattern_matches("slug", "my-referral-1"));
        assert!(!pattern_matches("slug", "Not A Slug"));
        assert!(pattern_matches("digits", "12345"));
        assert!(!pattern_matches("digits", "12a45"));
    }

    #[test]
    fn nominal_values_are_valid() {
        let spec = parse_spec(SIGNUP_SPEC).unwrap();
        for param in &spec.params {
            assert!(
                param.violation(&param.nominal()).is_none(),
                "{} nominal must be valid",
                param.name
            );
        }
    }

    #[test]
    fn unknown_keys_refused() {
        let text = r#"{"function":"f","params":[{"name":"x","type":"int","bogus":1}],"extra":true}"#;
        let problems = parse_spec(text).unwrap_err();
        assert_eq!(problems.len(), 2, "{:?}", problems);
    }
}
