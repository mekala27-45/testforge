//! Evaluation gates over labeled specs.
//!
//! Each gate states an exact expectation a reviewer can check by hand:
//! boundary sets, solved branch inputs, pairwise completeness, mutant
//! kills, dead branch detection, and refusal of broken specs.

use crate::cond::evaluate;
use crate::generate::{generate, Expected, Plan};
use crate::model::{parse_spec, Spec, Value};
use crate::report::json_report;
use crate::sample::{DEAD_BRANCH_SPEC, DISCOUNT_SPEC, SIGNUP_SPEC};
use crate::skeleton::{python_skeleton, rust_skeleton, typescript_skeleton};

pub struct Gate {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

fn gate(name: &str, passed: bool, detail: String) -> Gate {
    Gate {
        name: name.to_string(),
        passed,
        detail,
    }
}

fn input_of<'a>(plan: &'a Plan, case_name: &str, param: &str) -> Option<&'a Value> {
    plan.cases
        .iter()
        .find(|c| c.name == case_name)
        .and_then(|c| c.inputs.iter().find(|(name, _)| name == param))
        .map(|(_, value)| value)
}

pub fn run_eval() -> Vec<Gate> {
    let mut gates = Vec::new();
    let discount = parse_spec(DISCOUNT_SPEC).expect("discount spec parses");
    let plan = generate(&discount);

    // Boundary set for percent is exact.
    let percent_values: Vec<i64> = plan
        .cases
        .iter()
        .filter(|c| c.category == "boundary")
        .filter_map(|c| {
            c.inputs
                .iter()
                .find(|(name, _)| name == "percent")
                .and_then(|(_, v)| match v {
                    Value::Int(i) => Some(*i),
                    _ => None,
                })
        })
        .collect();
    let boundary_ok = [-1, 0, 1, 99, 100, 101]
        .iter()
        .all(|want| percent_values.contains(want));
    gates.push(gate(
        "boundary set exact",
        boundary_ok,
        format!("percent boundary values {:?}", percent_values),
    ));

    // Every branch taken and avoided, verified by re-evaluating the
    // condition on the solved inputs.
    let mut branches_ok = true;
    for branch in &discount.branches {
        let taken = plan
            .cases
            .iter()
            .find(|c| c.covers.contains(&format!("branch:{}:taken", branch.name)));
        let avoided = plan
            .cases
            .iter()
            .find(|c| c.covers.contains(&format!("branch:{}:avoided", branch.name)));
        match (taken, avoided) {
            (Some(t), Some(a)) => {
                if evaluate(&branch.when, &t.inputs) != Some(true)
                    || evaluate(&branch.when, &a.inputs) != Some(false)
                {
                    branches_ok = false;
                }
            }
            _ => branches_ok = false,
        }
    }
    gates.push(gate(
        "branch solving exact",
        branches_ok,
        format!("{} branches taken and avoided", discount.branches.len()),
    ));

    // Bulk branch really carries at least ten items.
    let bulk_len = input_of(&plan, "branch bulk order taken", "items")
        .and_then(|v| v.length())
        .unwrap_or(0);
    gates.push(gate(
        "bulk branch input size",
        bulk_len >= 10,
        format!("items length {}", bulk_len),
    ));

    // Null and empty classes present for nullable code and items.
    let null_ok = matches!(input_of(&plan, "code null", "code"), Some(Value::Null));
    let empty_ok = matches!(
        input_of(&plan, "items empty", "items"),
        Some(Value::Arr(items)) if items.is_empty()
    );
    gates.push(gate(
        "null and empty classes",
        null_ok && empty_ok,
        format!("code null {}, items empty {}", null_ok, empty_ok),
    ));

    // Pairwise completeness.
    gates.push(gate(
        "pairwise complete",
        plan.pairwise_pairs > 0 && plan.pairwise_covered == plan.pairwise_pairs,
        format!("{} of {} pairs", plan.pairwise_covered, plan.pairwise_pairs),
    ));

    // Coverage accounting: every declared item covered on this spec.
    gates.push(gate(
        "coverage complete",
        plan.coverage_rate() == 1.0,
        format!(
            "{} of {} items",
            plan.coverage
                .iter()
                .filter(|item| !item.covered_by.is_empty())
                .count(),
            plan.coverage.len()
        ),
    ));

    // Mutation kill rate: boundary and branch cases should kill the
    // operator flips and constant shifts.
    gates.push(gate(
        "mutant kill rate",
        plan.mutant_kill_rate() >= 0.9,
        format!(
            "{} of {} killed",
            plan.mutants
                .iter()
                .filter(|m| m.killed_by.is_some())
                .count(),
            plan.mutants.len()
        ),
    ));

    // Signup spec: enum values, invalid enum, pattern break, minor.
    let signup = parse_spec(SIGNUP_SPEC).expect("signup spec parses");
    let signup_plan = generate(&signup);
    let enum_ok = ["free", "pro", "team"].iter().all(|value| {
        signup_plan.cases.iter().any(|c| {
            c.inputs
                .iter()
                .any(|(name, v)| name == "tier" && matches!(v, Value::Str(s) if s == value))
        })
    });
    let invalid_enum_error = signup_plan
        .cases
        .iter()
        .find(|c| c.name == "tier undeclared value")
        .map(|c| c.expected.is_error())
        .unwrap_or(false);
    let pattern_error = signup_plan
        .cases
        .iter()
        .find(|c| c.name == "email breaking pattern")
        .map(|c| c.expected.is_error())
        .unwrap_or(false);
    gates.push(gate(
        "enum and pattern classes",
        enum_ok && invalid_enum_error && pattern_error,
        format!(
            "enum {}, invalid rejected {}, pattern rejected {}",
            enum_ok, invalid_enum_error, pattern_error
        ),
    ));

    // Dead branch detection.
    let dead = parse_spec(DEAD_BRANCH_SPEC).expect("dead branch spec parses");
    let dead_plan = generate(&dead);
    let dead_note = dead_plan
        .branches
        .iter()
        .find(|b| b.name == "impossible window")
        .map(|b| b.taken_case.is_none() && b.note.contains("no valid input"))
        .unwrap_or(false);
    let top_ok = dead_plan
        .branches
        .iter()
        .find(|b| b.name == "top band")
        .map(|b| b.taken_case.is_some() && b.avoided_case.is_some())
        .unwrap_or(false);
    gates.push(gate(
        "dead branch detected",
        dead_note && top_ok,
        format!("impossible window flagged {}, top band solved {}", dead_note, top_ok),
    ));

    // Refusals list every problem at once.
    let broken = r#"{
      "function": "broken",
      "params": [
        {"name": "x", "type": "int", "min": 10, "max": 5},
        {"name": "x", "type": "int"},
        {"name": "y", "type": "widget"},
        {"name": "z", "type": "enum"}
      ],
      "branches": [
        {"name": "bad", "when": "nope > 3"},
        {"name": "worse", "when": "x >> 3"}
      ]
    }"#;
    let refusal = parse_spec(broken);
    let problem_count = refusal.as_ref().map(|_| 0).unwrap_or_else(|p| p.len());
    gates.push(gate(
        "invalid spec refused",
        refusal.is_err() && problem_count >= 5,
        format!("{} problems listed", problem_count),
    ));

    // Skeletons carry every case id in all three languages.
    let rust = rust_skeleton(&discount, &plan);
    let ts = typescript_skeleton(&discount, &plan);
    let py = python_skeleton(&discount, &plan);
    let skeletons_ok = plan.cases.iter().all(|case| {
        rust.contains(&case.id) && ts.contains(&case.id) && py.contains(&case.id)
    });
    gates.push(gate(
        "skeletons complete",
        skeletons_ok,
        format!("{} case ids in Rust, TypeScript, and Python", plan.cases.len()),
    ));

    // Determinism: same spec, byte identical report.
    let again = generate(&discount);
    gates.push(gate(
        "deterministic output",
        json_report(&discount, &plan) == json_report(&discount, &again),
        "two runs byte identical".to_string(),
    ));

    // Check both sides of the oracle, including in-range inputs that
    // trigger a declared error and guards that overlap a numeric boundary.
    let guarded = parse_spec(r#"{
        "function": "guarded",
        "params": [{"name":"blocked","type":"bool"}],
        "errors": [{"name":"denied","when":"blocked == true","error":"Denied"}]
    }"#).unwrap();
    let guarded_plan = generate(&guarded);
    let expectations_ok = [(&discount, &plan), (&signup, &signup_plan), (&guarded, &guarded_plan)]
        .iter()
        .all(|(spec, plan)| {
            plan.cases.iter().enumerate().all(|(i, case)| {
                if plan.cases[..i].iter().any(|other| other.inputs == case.inputs) {
                    return false;
                }
                if let Some(rule) = spec.errors.iter()
                    .find(|rule| evaluate(&rule.when, &case.inputs) == Some(true))
                {
                    return matches!(&case.expected, Expected::Error(name) if name == rule.error.as_ref().unwrap_or(&rule.name));
                }
                if let Some(error) = spec.branches.iter().find_map(|branch| {
                    branch.error.as_ref().filter(|_| evaluate(&branch.when, &case.inputs) == Some(true))
                }) {
                    return matches!(&case.expected, Expected::Error(name) if name == error);
                }
                let invalid = spec.params.iter().any(|param| {
                    case.inputs.iter()
                        .find(|(name, _)| name == &param.name)
                        .map(|(_, value)| param.violation(value).is_some())
                        .unwrap_or(true)
                });
                case.expected.is_error() == invalid
            })
        });
    gates.push(gate(
        "expectations consistent",
        expectations_ok,
        "each input has one outcome consistent with declared errors and constraints".to_string(),
    ));

    gates
}

pub fn eval_passed(gates: &[Gate]) -> bool {
    gates.iter().all(|g| g.passed)
}

pub fn spec_summary(spec: &Spec) -> String {
    format!(
        "{} with {} params, {} branches, {} errors, {} invariants",
        spec.function,
        spec.params.len(),
        spec.branches.len(),
        spec.errors.len(),
        spec.invariants.len()
    )
}
