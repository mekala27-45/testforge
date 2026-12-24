//! Coverage plan reports in Markdown, HTML, and JSON.

use crate::generate::Plan;
use crate::json::{escape_html, Json};
use crate::model::{Spec, Value};

fn percent(rate: f64) -> String {
    format!("{:.1}%", rate * 100.0)
}

pub fn summary_lines(spec: &Spec, plan: &Plan) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!(
        "{}: {} cases, coverage {} of {} items ({})",
        spec.function,
        plan.cases.len(),
        plan.coverage
            .iter()
            .filter(|item| !item.covered_by.is_empty())
            .count(),
        plan.coverage.len(),
        percent(plan.coverage_rate())
    ));
    for category in [
        "happy",
        "boundary",
        "equivalence",
        "null",
        "empty",
        "branch",
        "error",
        "pairwise",
        "three-way",
    ] {
        let count = plan.count_category(category);
        if count > 0 {
            lines.push(format!("  {}: {}", category, count));
        }
    }
    lines.push(format!(
        "  pairwise pairs: {} of {}",
        plan.pairwise_covered, plan.pairwise_pairs
    ));
    if let Some(triples) = &plan.three_way {
        lines.push(format!("  three-way triples: {} of {}", triples.covered, triples.total));
    }
    lines.push(format!(
        "  mutants killed: {} of {} ({})",
        plan.mutants
            .iter()
            .filter(|m| m.killed_by.is_some())
            .count(),
        plan.mutants.len(),
        percent(plan.mutant_kill_rate())
    ));
    for status in &plan.branches {
        if !status.note.is_empty() {
            lines.push(format!("  {} {}: {}", status.kind, status.name, status.note));
        }
    }
    lines
}

pub fn markdown_report(spec: &Spec, plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Test plan for {}\n\n", spec.function));
    if !spec.description.is_empty() {
        out.push_str(&format!("{}\n\n", spec.description));
    }
    out.push_str("## Summary\n\n");
    for line in summary_lines(spec, plan) {
        out.push_str(&format!("- {}\n", line.trim()));
    }
    out.push_str("\n## Parameters\n\n| name | type | constraints |\n| --- | --- | --- |\n");
    for param in &spec.params {
        let mut constraints = Vec::new();
        if let Some(lo) = param.min {
            constraints.push(format!("min {}", crate::model::fmt_num(lo)));
        }
        if let Some(hi) = param.max {
            constraints.push(format!("max {}", crate::model::fmt_num(hi)));
        }
        if let Some(lo) = param.min_length {
            constraints.push(format!("min length {}", lo));
        }
        if let Some(hi) = param.max_length {
            constraints.push(format!("max length {}", hi));
        }
        if let Some(pattern) = &param.pattern {
            constraints.push(format!("pattern {}", pattern));
        }
        if !param.values.is_empty() {
            constraints.push(format!("values {}", param.values.join(", ")));
        }
        if param.nullable {
            constraints.push("nullable".to_string());
        }
        out.push_str(&format!(
            "| {} | {} | {} |\n",
            param.name,
            param.ty.name(),
            if constraints.is_empty() {
                "none".to_string()
            } else {
                constraints.join(", ")
            }
        ));
    }
    if !spec.invariants.is_empty() {
        out.push_str("\n## Invariants\n\n");
        for invariant in &spec.invariants {
            out.push_str(&format!("- {}\n", invariant));
        }
    }
    out.push_str("\n## Branches\n\n| kind | name | condition | taken | avoided | note |\n| --- | --- | --- | --- | --- | --- |\n");
    for status in &plan.branches {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            status.kind,
            status.name,
            status.condition,
            status.taken_case.as_deref().unwrap_or("none"),
            status.avoided_case.as_deref().unwrap_or("none"),
            status.note
        ));
    }
    out.push_str("\n## Coverage\n\n| item | covered by |\n| --- | --- |\n");
    for item in &plan.coverage {
        out.push_str(&format!(
            "| {} | {} |\n",
            item.label,
            if item.covered_by.is_empty() {
                "UNCOVERED".to_string()
            } else {
                item.covered_by.join(", ")
            }
        ));
    }
    out.push_str("\n## Cases\n\n| id | category | name | inputs | expected |\n| --- | --- | --- | --- | --- |\n");
    for case in &plan.cases {
        let inputs: Vec<String> = case
            .inputs
            .iter()
            .map(|(name, value)| format!("{}={}", name, value.display()))
            .collect();
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            case.id,
            case.category,
            case.name,
            inputs.join(", ").replace('|', "/"),
            case.expected.text()
        ));
    }
    out.push_str("\n## Mutation hints\n\n| branch | mutant | killed by | hint |\n| --- | --- | --- | --- |\n");
    for mutant in &plan.mutants {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            mutant.branch,
            mutant.description.replace('|', "/"),
            mutant.killed_by.as_deref().unwrap_or("SURVIVED"),
            mutant.hint
        ));
    }
    out
}

pub fn html_report(spec: &Spec, plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str(&format!(
        "<title>Test plan for {}</title>\n",
        escape_html(&spec.function)
    ));
    out.push_str("<style>body{font-family:system-ui,sans-serif;margin:2rem;line-height:1.5}table{border-collapse:collapse;margin:1rem 0}td,th{border:1px solid #ccc;padding:.35rem .6rem;text-align:left}.uncovered{color:#b00020;font-weight:600}</style>\n</head>\n<body>\n");
    out.push_str(&format!("<h1>Test plan for {}</h1>\n", escape_html(&spec.function)));
    if !spec.description.is_empty() {
        out.push_str(&format!("<p>{}</p>\n", escape_html(&spec.description)));
    }
    out.push_str("<h2>Summary</h2>\n<ul>\n");
    for line in summary_lines(spec, plan) {
        out.push_str(&format!("<li>{}</li>\n", escape_html(line.trim())));
    }
    out.push_str("</ul>\n<h2>Coverage</h2>\n<table>\n<tr><th>Item</th><th>Covered by</th></tr>\n");
    for item in &plan.coverage {
        if item.covered_by.is_empty() {
            out.push_str(&format!(
                "<tr><td>{}</td><td class=\"uncovered\">UNCOVERED</td></tr>\n",
                escape_html(&item.label)
            ));
        } else {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                escape_html(&item.label),
                escape_html(&item.covered_by.join(", "))
            ));
        }
    }
    out.push_str("</table>\n<h2>Cases</h2>\n<table>\n<tr><th>Id</th><th>Category</th><th>Name</th><th>Inputs</th><th>Expected</th></tr>\n");
    for case in &plan.cases {
        let inputs: Vec<String> = case
            .inputs
            .iter()
            .map(|(name, value)| format!("{}={}", name, value.display()))
            .collect();
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&case.id),
            escape_html(&case.category),
            escape_html(&case.name),
            escape_html(&inputs.join(", ")),
            escape_html(&case.expected.text())
        ));
    }
    out.push_str("</table>\n<h2>Mutation hints</h2>\n<table>\n<tr><th>Branch</th><th>Mutant</th><th>Killed by</th><th>Hint</th></tr>\n");
    for mutant in &plan.mutants {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&mutant.branch),
            escape_html(&mutant.description),
            escape_html(mutant.killed_by.as_deref().unwrap_or("SURVIVED")),
            escape_html(&mutant.hint)
        ));
    }
    out.push_str("</table>\n</body>\n</html>\n");
    out
}

pub fn json_report(spec: &Spec, plan: &Plan) -> String {
    let cases: Vec<Json> = plan
        .cases
        .iter()
        .map(|case| {
            Json::Obj(vec![
                ("id".to_string(), Json::Str(case.id.clone())),
                ("name".to_string(), Json::Str(case.name.clone())),
                ("category".to_string(), Json::Str(case.category.clone())),
                (
                    "inputs".to_string(),
                    Json::Obj(
                        case.inputs
                            .iter()
                            .filter(|(_, value)| !matches!(value, Value::Missing))
                            .map(|(name, value)| (name.clone(), value.to_json()))
                            .collect(),
                    ),
                ),
                (
                    "omitted".to_string(),
                    Json::Arr(
                        case.inputs
                            .iter()
                            .filter(|(_, value)| matches!(value, Value::Missing))
                            .map(|(name, _)| Json::Str(name.clone()))
                            .collect(),
                    ),
                ),
                (
                    "expected".to_string(),
                    Json::Str(case.expected.text()),
                ),
                ("rationale".to_string(), Json::Str(case.rationale.clone())),
                (
                    "covers".to_string(),
                    Json::Arr(
                        case.covers
                            .iter()
                            .map(|c| Json::Str(c.clone()))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let coverage: Vec<Json> = plan
        .coverage
        .iter()
        .map(|item| {
            Json::Obj(vec![
                ("id".to_string(), Json::Str(item.id.clone())),
                ("label".to_string(), Json::Str(item.label.clone())),
                (
                    "covered_by".to_string(),
                    Json::Arr(
                        item.covered_by
                            .iter()
                            .map(|c| Json::Str(c.clone()))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let branches: Vec<Json> = plan
        .branches
        .iter()
        .map(|status| {
            Json::Obj(vec![
                ("kind".to_string(), Json::Str(status.kind.clone())),
                ("name".to_string(), Json::Str(status.name.clone())),
                (
                    "condition".to_string(),
                    Json::Str(status.condition.clone()),
                ),
                (
                    "taken_case".to_string(),
                    status
                        .taken_case
                        .as_ref()
                        .map(|c| Json::Str(c.clone()))
                        .unwrap_or(Json::Null),
                ),
                (
                    "avoided_case".to_string(),
                    status
                        .avoided_case
                        .as_ref()
                        .map(|c| Json::Str(c.clone()))
                        .unwrap_or(Json::Null),
                ),
                ("note".to_string(), Json::Str(status.note.clone())),
            ])
        })
        .collect();
    let mutants: Vec<Json> = plan
        .mutants
        .iter()
        .map(|mutant| {
            Json::Obj(vec![
                ("branch".to_string(), Json::Str(mutant.branch.clone())),
                (
                    "description".to_string(),
                    Json::Str(mutant.description.clone()),
                ),
                (
                    "killed_by".to_string(),
                    mutant
                        .killed_by
                        .as_ref()
                        .map(|c| Json::Str(c.clone()))
                        .unwrap_or(Json::Null),
                ),
                ("hint".to_string(), Json::Str(mutant.hint.clone())),
            ])
        })
        .collect();
    let mut fields = vec![
        ("function".to_string(), Json::Str(spec.function.clone())),
        (
            "coverage_rate".to_string(),
            Json::Float((plan.coverage_rate() * 10000.0).round() / 10000.0),
        ),
        (
            "mutant_kill_rate".to_string(),
            Json::Float((plan.mutant_kill_rate() * 10000.0).round() / 10000.0),
        ),
        (
            "pairwise".to_string(),
            Json::Obj(vec![
                ("pairs".to_string(), Json::Int(plan.pairwise_pairs as i64)),
                (
                    "covered".to_string(),
                    Json::Int(plan.pairwise_covered as i64),
                ),
            ]),
        ),
        ("cases".to_string(), Json::Arr(cases)),
        ("coverage".to_string(), Json::Arr(coverage)),
        ("branches".to_string(), Json::Arr(branches)),
        ("mutants".to_string(), Json::Arr(mutants)),
    ];
    if let Some(triples) = &plan.three_way {
        fields.push((
            "three_way".into(),
            Json::Obj(vec![
                ("baseline".into(), Json::Int(triples.baseline as i64)),
                ("covered".into(), Json::Int(triples.covered as i64)),
                ("total".into(), Json::Int(triples.total as i64)),
            ]),
        ));
    }
    Json::Obj(fields).to_string_pretty()
}
