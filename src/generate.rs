//! Case generation: boundaries, equivalence classes, null and empty
//! inputs, branch solving, pairwise combinations, coverage accounting,
//! and mutation hints.
//!
//! Every case carries the coverage items it exercises, so the plan can
//! state exactly what is covered and what is not, instead of a case
//! count that means nothing on its own.

use crate::cond::{evaluate, number_value, sized_value, solve, Cmp, Expr, SolveResult};
use crate::model::{fmt_num, round2, Branch, Param, ParamType, Spec, Value};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq)]
pub enum Expected {
    Returns,
    Error(String),
}

impl Expected {
    pub fn text(&self) -> String {
        match self {
            Expected::Returns => "returns a value".to_string(),
            Expected::Error(name) => format!("error: {}", name),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Expected::Error(_))
    }
}

#[derive(Debug, Clone)]
pub struct Case {
    pub id: String,
    pub name: String,
    pub category: String,
    pub inputs: Vec<(String, Value)>,
    pub expected: Expected,
    pub rationale: String,
    pub covers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CoverageItem {
    pub id: String,
    pub label: String,
    pub covered_by: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct BranchStatus {
    pub name: String,
    pub kind: String,
    pub condition: String,
    pub taken_case: Option<String>,
    pub avoided_case: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct Mutant {
    pub branch: String,
    pub description: String,
    pub killed_by: Option<String>,
    pub hint: String,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub cases: Vec<Case>,
    pub coverage: Vec<CoverageItem>,
    pub branches: Vec<BranchStatus>,
    pub mutants: Vec<Mutant>,
    pub pairwise_pairs: usize,
    pub pairwise_covered: usize,
}

impl Plan {
    pub fn coverage_rate(&self) -> f64 {
        if self.coverage.is_empty() {
            return 1.0;
        }
        let covered = self
            .coverage
            .iter()
            .filter(|item| !item.covered_by.is_empty())
            .count();
        covered as f64 / self.coverage.len() as f64
    }

    pub fn mutant_kill_rate(&self) -> f64 {
        if self.mutants.is_empty() {
            return 1.0;
        }
        let killed = self
            .mutants
            .iter()
            .filter(|m| m.killed_by.is_some())
            .count();
        killed as f64 / self.mutants.len() as f64
    }

    pub fn count_category(&self, category: &str) -> usize {
        self.cases.iter().filter(|c| c.category == category).count()
    }
}

struct Builder<'a> {
    spec: &'a Spec,
    cases: Vec<Case>,
    items: Vec<(String, String)>,
}

impl<'a> Builder<'a> {
    fn item(&mut self, id: &str, label: String) {
        if !self.items.iter().any(|(existing, _)| existing == id) {
            self.items.push((id.to_string(), label));
        }
    }

    fn add(
        &mut self,
        name: String,
        category: &str,
        inputs: Vec<(String, Value)>,
        expected: Expected,
        rationale: String,
        covers: Vec<String>,
    ) {
        let signature = case_signature(&inputs, &expected);
        if let Some(existing) = self
            .cases
            .iter_mut()
            .find(|c| case_signature(&c.inputs, &c.expected) == signature)
        {
            for cover in covers {
                if !existing.covers.contains(&cover) {
                    existing.covers.push(cover);
                }
            }
            return;
        }
        self.cases.push(Case {
            id: String::new(),
            name,
            category: category.to_string(),
            inputs,
            expected,
            rationale,
            covers,
        });
    }

    fn variant(&self, param: &Param, value: Value) -> Vec<(String, Value)> {
        let mut inputs = self.spec.nominal_inputs();
        if let Some(slot) = inputs.iter_mut().find(|(name, _)| name == &param.name) {
            slot.1 = value;
        }
        inputs
    }

    fn expected_for(&self, inputs: &[(String, Value)]) -> Expected {
        for param in &self.spec.params {
            if let Some((_, value)) = inputs.iter().find(|(name, _)| name == &param.name) {
                if let Some(problem) = param.violation(value) {
                    return Expected::Error(problem);
                }
            }
        }
        Expected::Returns
    }
}

fn case_signature(inputs: &[(String, Value)], expected: &Expected) -> String {
    let parts: Vec<String> = inputs
        .iter()
        .map(|(name, value)| format!("{}={}", name, value.signature()))
        .collect();
    format!(
        "{}|{}",
        parts.join(";"),
        if expected.is_error() { "error" } else { "ok" }
    )
}

pub fn generate(spec: &Spec) -> Plan {
    let mut builder = Builder {
        spec,
        cases: Vec::new(),
        items: Vec::new(),
    };

    declare_items(&mut builder);

    // Happy path first: every other case varies from this baseline.
    let nominal = spec.nominal_inputs();
    let mut happy_covers = vec!["happy:nominal".to_string()];
    for param in &spec.params {
        happy_covers.push(format!("equivalence:{}:in-range", param.name));
    }
    builder.add(
        "nominal inputs".to_string(),
        "happy",
        nominal,
        Expected::Returns,
        "Every param in the middle of its allowed space. The baseline other cases vary from."
            .to_string(),
        happy_covers,
    );

    for param in &spec.params {
        param_cases(&mut builder, param);
    }

    let mut branch_status = Vec::new();
    for branch in &spec.branches {
        branch_status.push(branch_cases(&mut builder, branch, "branch"));
    }
    for branch in &spec.errors {
        branch_status.push(branch_cases(&mut builder, branch, "error"));
    }

    let (pairs, covered) = pairwise_cases(&mut builder);

    // Assign ids in generation order, then resolve coverage and
    // branch references against the final case list.
    for (index, case) in builder.cases.iter_mut().enumerate() {
        case.id = format!("case-{:03}", index + 1);
    }
    let cases = builder.cases;
    let coverage: Vec<CoverageItem> = builder
        .items
        .iter()
        .map(|(id, label)| CoverageItem {
            id: id.clone(),
            label: label.clone(),
            covered_by: cases
                .iter()
                .filter(|c| c.covers.iter().any(|cover| cover == id))
                .map(|c| c.id.clone())
                .collect(),
        })
        .collect();

    for status in branch_status.iter_mut() {
        status.taken_case = cases
            .iter()
            .find(|c| {
                c.covers
                    .contains(&format!("{}:{}:taken", status.kind, status.name))
            })
            .map(|c| c.id.clone());
        status.avoided_case = cases
            .iter()
            .find(|c| {
                c.covers
                    .contains(&format!("{}:{}:avoided", status.kind, status.name))
            })
            .map(|c| c.id.clone());
    }

    let mutants = mutation_hints(spec, &cases);

    Plan {
        cases,
        coverage,
        branches: branch_status,
        mutants,
        pairwise_pairs: pairs,
        pairwise_covered: covered,
    }
}

fn declare_items(builder: &mut Builder) {
    builder.item("happy:nominal", "nominal happy path".to_string());
    for param in &builder.spec.params {
        builder.item(
            &format!("equivalence:{}:in-range", param.name),
            format!("{} inside its allowed space", param.name),
        );
        builder.item(
            &format!("null:{}", param.name),
            if param.nullable {
                format!("{} passed as null", param.name)
            } else {
                format!("{} passed as null and rejected", param.name)
            },
        );
        builder.item(
            &format!("missing:{}", param.name),
            format!("{} omitted entirely", param.name),
        );
        match param.ty {
            ParamType::Int | ParamType::Float => {
                if param.min.is_some() {
                    builder.item(
                        &format!("boundary:{}:min", param.name),
                        format!("{} exactly at minimum", param.name),
                    );
                    builder.item(
                        &format!("boundary:{}:below-min", param.name),
                        format!("{} one step below minimum", param.name),
                    );
                }
                if param.max.is_some() {
                    builder.item(
                        &format!("boundary:{}:max", param.name),
                        format!("{} exactly at maximum", param.name),
                    );
                    builder.item(
                        &format!("boundary:{}:above-max", param.name),
                        format!("{} one step above maximum", param.name),
                    );
                }
                builder.item(
                    &format!("equivalence:{}:zero", param.name),
                    format!("{} at zero", param.name),
                );
                builder.item(
                    &format!("equivalence:{}:negative", param.name),
                    format!("{} negative", param.name),
                );
            }
            ParamType::Str | ParamType::Array => {
                builder.item(
                    &format!("empty:{}", param.name),
                    format!("{} empty", param.name),
                );
                if param.min_length.map(|lo| lo > 0).unwrap_or(false) {
                    builder.item(
                        &format!("boundary:{}:min-length", param.name),
                        format!("{} exactly at minimum length", param.name),
                    );
                }
                if param.max_length.is_some() {
                    builder.item(
                        &format!("boundary:{}:max-length", param.name),
                        format!("{} exactly at maximum length", param.name),
                    );
                    builder.item(
                        &format!("boundary:{}:above-max-length", param.name),
                        format!("{} one past maximum length", param.name),
                    );
                }
                if param.ty == ParamType::Str {
                    builder.item(
                        &format!("equivalence:{}:whitespace", param.name),
                        format!("{} whitespace only", param.name),
                    );
                    if param.pattern.is_some() {
                        builder.item(
                            &format!("equivalence:{}:pattern-break", param.name),
                            format!("{} breaking its pattern", param.name),
                        );
                    }
                } else {
                    builder.item(
                        &format!("equivalence:{}:single", param.name),
                        format!("{} with one item", param.name),
                    );
                    builder.item(
                        &format!("equivalence:{}:duplicates", param.name),
                        format!("{} with duplicate items", param.name),
                    );
                }
            }
            ParamType::Bool => {
                builder.item(
                    &format!("equivalence:{}:true", param.name),
                    format!("{} true", param.name),
                );
                builder.item(
                    &format!("equivalence:{}:false", param.name),
                    format!("{} false", param.name),
                );
            }
            ParamType::Enum => {
                for value in &param.values {
                    builder.item(
                        &format!("equivalence:{}:{}", param.name, value),
                        format!("{} set to {}", param.name, value),
                    );
                }
                builder.item(
                    &format!("equivalence:{}:invalid", param.name),
                    format!("{} set to an undeclared value", param.name),
                );
            }
        }
    }
    for branch in &builder.spec.branches {
        builder.item(
            &format!("branch:{}:taken", branch.name),
            format!("branch {} taken", branch.name),
        );
        builder.item(
            &format!("branch:{}:avoided", branch.name),
            format!("branch {} avoided", branch.name),
        );
    }
    for branch in &builder.spec.errors {
        builder.item(
            &format!("error:{}:taken", branch.name),
            format!("error {} raised", branch.name),
        );
    }
    builder.item(
        "pairwise:pairs",
        "every pair of representative values combined".to_string(),
    );
}

fn param_cases(builder: &mut Builder, param: &Param) {
    // Null and missing apply to every param.
    let inputs = builder.variant(param, Value::Null);
    let expected = builder.expected_for(&inputs);
    builder.add(
        format!("{} null", param.name),
        "null",
        inputs,
        expected,
        if param.nullable {
            format!("{} is nullable, so null is a real input path.", param.name)
        } else {
            format!("{} is not nullable, so null must be rejected cleanly.", param.name)
        },
        vec![format!("null:{}", param.name)],
    );
    let inputs = builder.variant(param, Value::Missing);
    builder.add(
        format!("{} missing", param.name),
        "null",
        inputs,
        Expected::Error(format!("{} is missing", param.name)),
        format!("Callers forget arguments. {} omitted must fail loudly.", param.name),
        vec![format!("missing:{}", param.name)],
    );

    match param.ty {
        ParamType::Int | ParamType::Float => numeric_cases(builder, param),
        ParamType::Str => string_cases(builder, param),
        ParamType::Array => array_cases(builder, param),
        ParamType::Bool => {
            for value in [true, false] {
                let inputs = builder.variant(param, Value::Bool(value));
                builder.add(
                    format!("{} {}", param.name, value),
                    "equivalence",
                    inputs,
                    Expected::Returns,
                    format!("Both sides of {} get exercised.", param.name),
                    vec![format!("equivalence:{}:{}", param.name, value)],
                );
            }
        }
        ParamType::Enum => {
            for value in &param.values {
                let inputs = builder.variant(param, Value::Str(value.clone()));
                builder.add(
                    format!("{} {}", param.name, value),
                    "equivalence",
                    inputs,
                    Expected::Returns,
                    format!("Declared value {} of {}.", value, param.name),
                    vec![format!("equivalence:{}:{}", param.name, value)],
                );
            }
            let inputs = builder.variant(param, Value::Str("__undeclared__".to_string()));
            let expected = builder.expected_for(&inputs);
            builder.add(
                format!("{} undeclared value", param.name),
                "error",
                inputs,
                expected,
                format!("A value outside the declared set for {} must be rejected.", param.name),
                vec![format!("equivalence:{}:invalid", param.name)],
            );
        }
    }
}

fn numeric_cases(builder: &mut Builder, param: &Param) {
    let step = param.step();
    let mut points: Vec<(f64, String, String, String)> = Vec::new();
    if let Some(lo) = param.min {
        points.push((
            lo - step,
            format!("{} below minimum", param.name),
            format!("boundary:{}:below-min", param.name),
            format!(
                "One step under the minimum {} is where off by one guards fail.",
                fmt_num(lo)
            ),
        ));
        points.push((
            lo,
            format!("{} at minimum", param.name),
            format!("boundary:{}:min", param.name),
            format!("Exactly the minimum {} must be accepted.", fmt_num(lo)),
        ));
        points.push((
            lo + step,
            format!("{} just above minimum", param.name),
            format!("equivalence:{}:in-range", param.name),
            "First value inside the range.".to_string(),
        ));
    }
    if let Some(hi) = param.max {
        points.push((
            hi - step,
            format!("{} just below maximum", param.name),
            format!("equivalence:{}:in-range", param.name),
            "Last value inside the range.".to_string(),
        ));
        points.push((
            hi,
            format!("{} at maximum", param.name),
            format!("boundary:{}:max", param.name),
            format!("Exactly the maximum {} must be accepted.", fmt_num(hi)),
        ));
        points.push((
            hi + step,
            format!("{} above maximum", param.name),
            format!("boundary:{}:above-max", param.name),
            format!(
                "One step over the maximum {} is where off by one guards fail.",
                fmt_num(hi)
            ),
        ));
    }
    points.push((
        0.0,
        format!("{} zero", param.name),
        format!("equivalence:{}:zero", param.name),
        "Zero is its own equivalence class in most numeric code.".to_string(),
    ));
    points.push((
        -step.max(1.0),
        format!("{} negative", param.name),
        format!("equivalence:{}:negative", param.name),
        "A negative value checks sign handling.".to_string(),
    ));

    for (value, name, cover, rationale) in points {
        let inputs = builder.variant(param, number_value(param, value));
        let expected = builder.expected_for(&inputs);
        let category = if cover.starts_with("boundary")
            || name.contains("just above")
            || name.contains("just below")
        {
            "boundary"
        } else if expected.is_error() {
            "error"
        } else {
            "equivalence"
        };
        builder.add(name, category, inputs, expected, rationale, vec![cover]);
    }
}

fn string_cases(builder: &mut Builder, param: &Param) {
    let mut points: Vec<(String, String, String, String)> = Vec::new();
    points.push((
        String::new(),
        format!("{} empty", param.name),
        format!("empty:{}", param.name),
        "Empty string is the classic unhandled input.".to_string(),
    ));
    points.push((
        "   ".to_string(),
        format!("{} whitespace only", param.name),
        format!("equivalence:{}:whitespace", param.name),
        "Whitespace only looks present but carries nothing.".to_string(),
    ));
    if let Some(lo) = param.min_length {
        if lo > 0 {
            points.push((
                param.string_of_length(lo),
                format!("{} at minimum length", param.name),
                format!("boundary:{}:min-length", param.name),
                format!("Exactly {} chars must be accepted.", lo),
            ));
        }
    }
    if let Some(hi) = param.max_length {
        points.push((
            param.string_of_length(hi),
            format!("{} at maximum length", param.name),
            format!("boundary:{}:max-length", param.name),
            format!("Exactly {} chars must be accepted.", hi),
        ));
        points.push((
            param.string_of_length(hi + 1),
            format!("{} above maximum length", param.name),
            format!("boundary:{}:above-max-length", param.name),
            format!("{} chars is one past the limit.", hi + 1),
        ));
    }
    if let Some(pattern) = &param.pattern {
        let broken = match pattern.as_str() {
            "digits" => "12a45".to_string(),
            "alpha" => "abc123".to_string(),
            "alphanumeric" => "abc-123!".to_string(),
            "slug" => "Not A Slug".to_string(),
            "email" => "not-an-email".to_string(),
            _ => "!!!".to_string(),
        };
        points.push((
            broken,
            format!("{} breaking pattern", param.name),
            format!("equivalence:{}:pattern-break", param.name),
            format!("A value that breaks the {} pattern must be rejected.", pattern),
        ));
    }
    points.push((
        "héllo wörld ✓".to_string(),
        format!("{} unicode", param.name),
        format!("equivalence:{}:in-range", param.name),
        "Non ASCII text checks byte versus character length handling.".to_string(),
    ));

    for (value, name, cover, rationale) in points {
        let inputs = builder.variant(param, Value::Str(value));
        let expected = builder.expected_for(&inputs);
        let category = if cover.starts_with("boundary") {
            "boundary"
        } else if cover.starts_with("empty") {
            "empty"
        } else if expected.is_error() {
            "error"
        } else {
            "equivalence"
        };
        builder.add(name, category, inputs, expected, rationale, vec![cover]);
    }
}

fn array_cases(builder: &mut Builder, param: &Param) {
    let mut points: Vec<(Value, String, String, String)> = Vec::new();
    points.push((
        Value::Arr(Vec::new()),
        format!("{} empty", param.name),
        format!("empty:{}", param.name),
        "Empty collection is where reducers and index zero access break.".to_string(),
    ));
    points.push((
        sized_value(param, 1),
        format!("{} single item", param.name),
        format!("equivalence:{}:single", param.name),
        "One item separates empty handling from many handling.".to_string(),
    ));
    if let Some(lo) = param.min_length {
        if lo > 1 {
            points.push((
                sized_value(param, lo),
                format!("{} at minimum length", param.name),
                format!("boundary:{}:min-length", param.name),
                format!("Exactly {} items must be accepted.", lo),
            ));
        }
    }
    if let Some(hi) = param.max_length {
        points.push((
            sized_value(param, hi),
            format!("{} at maximum length", param.name),
            format!("boundary:{}:max-length", param.name),
            format!("Exactly {} items must be accepted.", hi),
        ));
        points.push((
            sized_value(param, hi + 1),
            format!("{} above maximum length", param.name),
            format!("boundary:{}:above-max-length", param.name),
            format!("{} items is one past the limit.", hi + 1),
        ));
    }
    let elem = param
        .element
        .as_ref()
        .map(|e| e.nominal())
        .unwrap_or(Value::Int(1));
    points.push((
        Value::Arr(vec![elem.clone(), elem.clone(), elem]),
        format!("{} duplicates", param.name),
        format!("equivalence:{}:duplicates", param.name),
        "Duplicate items check whether uniqueness is assumed or enforced.".to_string(),
    ));

    for (value, name, cover, rationale) in points {
        let inputs = builder.variant(param, value);
        let expected = builder.expected_for(&inputs);
        let category = if cover.starts_with("boundary") {
            "boundary"
        } else if cover.starts_with("empty") {
            "empty"
        } else if expected.is_error() {
            "error"
        } else {
            "equivalence"
        };
        builder.add(name, category, inputs, expected, rationale, vec![cover]);
    }
}

fn branch_cases(builder: &mut Builder, branch: &Branch, kind: &str) -> BranchStatus {
    let mut note = String::new();
    match solve(builder.spec, &branch.when, true) {
        SolveResult::Solved(inputs) => {
            let expected = match &branch.error {
                Some(error) => Expected::Error(error.clone()),
                None => builder.expected_for(&inputs),
            };
            builder.add(
                format!("{} {} taken", kind, branch.name),
                kind,
                inputs,
                expected,
                format!(
                    "Inputs solved from the condition {} so the {} path runs.",
                    branch.when_text, branch.name
                ),
                vec![format!("{}:{}:taken", kind, branch.name)],
            );
        }
        SolveResult::Unsatisfiable(reason) => {
            note = format!("no valid input takes this {}: {}", kind, reason);
        }
    }
    if kind == "branch" {
        match solve(builder.spec, &branch.when, false) {
            SolveResult::Solved(inputs) => {
                let expected = builder.expected_for(&inputs);
                builder.add(
                    format!("branch {} avoided", branch.name),
                    "branch",
                    inputs,
                    expected,
                    format!(
                        "Inputs solved against the condition {} so the {} path stays off.",
                        branch.when_text, branch.name
                    ),
                    vec![format!("branch:{}:avoided", branch.name)],
                );
            }
            SolveResult::Unsatisfiable(reason) => {
                if note.is_empty() {
                    note = format!("every valid input takes this branch: {}", reason);
                }
            }
        }
    }
    // One case per comparison with that param exactly on the
    // threshold. These are the cases that kill flipped operators and
    // shifted constants, so they are generated, not left as hints.
    for cmp in branch.when.comparisons() {
        let param = match builder.spec.param(&cmp.param) {
            Some(param) => param.clone(),
            None => continue,
        };
        let threshold = if cmp.length {
            cmp.literal
                .as_f64()
                .map(|v| sized_value(&param, v.round().max(0.0) as usize))
        } else {
            match &cmp.literal {
                Value::Int(_) | Value::Float(_) => cmp
                    .literal
                    .as_f64()
                    .map(|v| number_value(&param, v)),
                Value::Null => None,
                other => Some(other.clone()),
            }
        };
        if let Some(value) = threshold {
            let mut inputs = match solve(builder.spec, &branch.when, true) {
                SolveResult::Solved(inputs) => inputs,
                SolveResult::Unsatisfiable(_) => builder.spec.nominal_inputs(),
            };
            if let Some(slot) = inputs.iter_mut().find(|(name, _)| name == &param.name) {
                slot.1 = value;
            }
            let taken = evaluate(&branch.when, &inputs) == Some(true);
            let expected = match (&branch.error, taken) {
                (Some(error), true) => Expected::Error(error.clone()),
                _ => builder.expected_for(&inputs),
            };
            let covers = if taken {
                vec![format!("{}:{}:taken", kind, branch.name)]
            } else if kind == "branch" {
                vec![format!("branch:{}:avoided", branch.name)]
            } else {
                Vec::new()
            };
            builder.add(
                format!("{} {} threshold {}", kind, branch.name, cmp.text()),
                kind,
                inputs,
                expected,
                format!(
                    "{} sits exactly on the threshold, where a flipped operator or shifted constant changes the outcome.",
                    cmp.param
                ),
                covers,
            );
        }
    }
    BranchStatus {
        name: branch.name.clone(),
        kind: kind.to_string(),
        condition: branch.when_text.clone(),
        taken_case: None,
        avoided_case: None,
        note,
    }
}

// ---------- pairwise ----------

fn representatives(param: &Param) -> Vec<Value> {
    let mut values: Vec<Value> = Vec::new();
    let mut push = |value: Value| {
        if param.violation(&value).is_none()
            && !values.iter().any(|v: &Value| v.signature() == value.signature())
        {
            values.push(value);
        }
    };
    match param.ty {
        ParamType::Int | ParamType::Float => {
            if let Some(lo) = param.min {
                push(number_value(param, lo));
            }
            push(param.nominal());
            if let Some(hi) = param.max {
                push(number_value(param, hi));
            }
            if param.min.is_none() && param.max.is_none() {
                let nominal = param.nominal().as_f64().unwrap_or(0.0);
                push(number_value(param, nominal - 10.0));
                push(number_value(param, nominal + 10.0));
            }
        }
        ParamType::Bool => {
            push(Value::Bool(true));
            push(Value::Bool(false));
        }
        ParamType::Enum => {
            for value in param.values.iter().take(4) {
                push(Value::Str(value.clone()));
            }
        }
        ParamType::Str | ParamType::Array => {
            push(sized_value(param, param.min_length.unwrap_or(0)));
            push(param.nominal());
            if let Some(hi) = param.max_length {
                push(sized_value(param, hi.min(24)));
            }
        }
    }
    if values.is_empty() {
        values.push(param.nominal());
    }
    values
}

fn pairwise_cases(builder: &mut Builder) -> (usize, usize) {
    let params = &builder.spec.params;
    if params.len() < 2 {
        return (0, 0);
    }
    let reps: Vec<Vec<Value>> = params.iter().map(representatives).collect();
    let mut uncovered: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    for i in 0..params.len() {
        for j in (i + 1)..params.len() {
            for a in 0..reps[i].len() {
                for b in 0..reps[j].len() {
                    uncovered.insert((i, a, j, b));
                }
            }
        }
    }
    let total = uncovered.len();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    while !uncovered.is_empty() && rows.len() < 128 {
        let mut row: Vec<usize> = vec![0; params.len()];
        for i in 0..params.len() {
            let mut best = 0;
            let mut best_gain = 0usize;
            for a in 0..reps[i].len() {
                let mut gain = 0;
                for j in 0..i {
                    if uncovered.contains(&(j, row[j], i, a)) {
                        gain += 1;
                    }
                }
                // Prefer values that also pair with later params often.
                for j in (i + 1)..params.len() {
                    for b in 0..reps[j].len() {
                        if uncovered.contains(&(i, a, j, b)) {
                            gain += 1;
                        }
                    }
                }
                if gain > best_gain {
                    best_gain = gain;
                    best = a;
                }
            }
            row[i] = best;
        }
        let mut gained = 0;
        for i in 0..params.len() {
            for j in (i + 1)..params.len() {
                if uncovered.remove(&(i, row[i], j, row[j])) {
                    gained += 1;
                }
            }
        }
        if gained == 0 {
            break;
        }
        rows.push(row);
    }
    let covered = total - uncovered.len();

    for (index, row) in rows.iter().enumerate() {
        let inputs: Vec<(String, Value)> = params
            .iter()
            .enumerate()
            .map(|(i, param)| (param.name.clone(), reps[i][row[i]].clone()))
            .collect();
        let expected = builder.expected_for(&inputs);
        let covers = if index + 1 == rows.len() && uncovered.is_empty() {
            vec!["pairwise:pairs".to_string()]
        } else {
            Vec::new()
        };
        builder.add(
            format!("pairwise combination {}", index + 1),
            "pairwise",
            inputs,
            expected,
            "Representative values combined so every pair of params meets in some case. Interaction bugs hide in pairs far more often than in triples.".to_string(),
            covers,
        );
    }
    (total, covered)
}

// ---------- mutation hints ----------

fn mutation_hints(spec: &Spec, cases: &[Case]) -> Vec<Mutant> {
    let mut mutants = Vec::new();
    let all: Vec<(&Branch, &str)> = spec
        .branches
        .iter()
        .map(|b| (b, "branch"))
        .chain(spec.errors.iter().map(|b| (b, "error")))
        .collect();
    for (branch, _kind) in all {
        let comparisons = branch.when.comparisons();
        for (index, cmp) in comparisons.iter().enumerate() {
            let mutated = mutate_at(&branch.when, index, &|c: &Cmp| Cmp {
                op: c.op.mutated(),
                ..c.clone()
            });
            mutants.push(make_mutant(
                spec,
                cases,
                branch,
                format!(
                    "flip {} to {} in {}",
                    cmp.op.text(),
                    cmp.op.mutated().text(),
                    cmp.text()
                ),
                mutated,
                format!(
                    "Add a case exactly on the boundary of {} so the flipped operator changes the outcome.",
                    cmp.text()
                ),
            ));
            if let Some(target) = cmp.literal.as_f64() {
                let step = spec
                    .param(&cmp.param)
                    .map(|p| if cmp.length { 1.0 } else { p.step() })
                    .unwrap_or(1.0);
                let param_for_shift = spec.param(&cmp.param).cloned();
                let shifted = mutate_at(&branch.when, index, &|c: &Cmp| {
                    let literal = match (&c.literal, &param_for_shift) {
                        (Value::Int(_), Some(param)) if !c.length => {
                            number_value(param, target + step)
                        }
                        (Value::Int(v), _) => Value::Int(v + 1),
                        (Value::Float(v), _) => Value::Float(round2(v + step)),
                        (other, _) => other.clone(),
                    };
                    Cmp {
                        literal,
                        ..c.clone()
                    }
                });
                mutants.push(make_mutant(
                    spec,
                    cases,
                    branch,
                    format!(
                        "shift the constant in {} from {} to {}",
                        cmp.text(),
                        fmt_num(target),
                        fmt_num(target + step)
                    ),
                    shifted,
                    format!(
                        "Add a case at {} exactly, where the shifted constant decides differently.",
                        cmp.text()
                    ),
                ));
            }
        }
        mutants.push(make_mutant(
            spec,
            cases,
            branch,
            format!("negate the whole condition {}", branch.when_text),
            Expr::Not(Box::new(branch.when.clone())),
            "A taken case and an avoided case together kill a negated condition.".to_string(),
        ));
        if let Some(swapped) = swap_connective(&branch.when) {
            mutants.push(make_mutant(
                spec,
                cases,
                branch,
                format!("swap the connective in {}", branch.when_text),
                swapped,
                "Add a case where one side holds and the other does not.".to_string(),
            ));
        }
    }
    mutants
}

fn make_mutant(
    _spec: &Spec,
    cases: &[Case],
    branch: &Branch,
    description: String,
    mutated: Expr,
    hint: String,
) -> Mutant {
    let killed_by = cases
        .iter()
        .find(|case| {
            let original = evaluate(&branch.when, &case.inputs);
            let changed = evaluate(&mutated, &case.inputs);
            matches!((original, changed), (Some(a), Some(b)) if a != b)
        })
        .map(|case| case.id.clone());
    Mutant {
        branch: branch.name.clone(),
        description,
        killed_by,
        hint,
    }
}

fn mutate_at(expr: &Expr, index: usize, f: &dyn Fn(&Cmp) -> Cmp) -> Expr {
    fn walk(expr: &Expr, index: usize, seen: &mut usize, f: &dyn Fn(&Cmp) -> Cmp) -> Expr {
        match expr {
            Expr::Cmp(cmp) => {
                let current = *seen;
                *seen += 1;
                if current == index {
                    Expr::Cmp(f(cmp))
                } else {
                    Expr::Cmp(cmp.clone())
                }
            }
            Expr::And(a, b) => Expr::And(
                Box::new(walk(a, index, seen, f)),
                Box::new(walk(b, index, seen, f)),
            ),
            Expr::Or(a, b) => Expr::Or(
                Box::new(walk(a, index, seen, f)),
                Box::new(walk(b, index, seen, f)),
            ),
            Expr::Not(inner) => Expr::Not(Box::new(walk(inner, index, seen, f))),
        }
    }
    walk(expr, index, &mut 0, f)
}

fn swap_connective(expr: &Expr) -> Option<Expr> {
    match expr {
        Expr::And(a, b) => Some(Expr::Or(a.clone(), b.clone())),
        Expr::Or(a, b) => Some(Expr::And(a.clone(), b.clone())),
        Expr::Not(inner) => swap_connective(inner).map(|e| Expr::Not(Box::new(e))),
        Expr::Cmp(_) => None,
    }
}
