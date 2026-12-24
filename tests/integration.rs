use testforge::cond::{evaluate, parse_condition, solve, SolveResult};
use testforge::generate::generate;
use testforge::model::{parse_spec, Value};
use testforge::report::{html_report, json_report, markdown_report};
use testforge::sample::{DEAD_BRANCH_SPEC, DISCOUNT_SPEC, SIGNUP_SPEC};
use testforge::skeleton::{python_skeleton, rust_skeleton, typescript_skeleton};

#[test]
fn discount_plan_covers_every_category() {
    let spec = parse_spec(DISCOUNT_SPEC).unwrap();
    let plan = generate(&spec);
    for category in [
        "happy",
        "boundary",
        "equivalence",
        "null",
        "empty",
        "branch",
        "error",
        "pairwise",
    ] {
        assert!(
            plan.count_category(category) > 0,
            "missing category {}",
            category
        );
    }
    assert_eq!(plan.coverage_rate(), 1.0);
    assert_eq!(plan.pairwise_covered, plan.pairwise_pairs);
}

#[test]
fn branch_inputs_decide_the_condition() {
    let spec = parse_spec(SIGNUP_SPEC).unwrap();
    let plan = generate(&spec);
    for branch in &spec.branches {
        let taken = plan
            .cases
            .iter()
            .find(|c| c.covers.contains(&format!("branch:{}:taken", branch.name)))
            .unwrap();
        let avoided = plan
            .cases
            .iter()
            .find(|c| c.covers.contains(&format!("branch:{}:avoided", branch.name)))
            .unwrap();
        assert_eq!(evaluate(&branch.when, &taken.inputs), Some(true));
        assert_eq!(evaluate(&branch.when, &avoided.inputs), Some(false));
    }
}

#[test]
fn solver_handles_ranges_and_disjunction() {
    let spec = parse_spec(DISCOUNT_SPEC).unwrap();
    let expr = parse_condition("percent >= 10 && percent < 20", &spec.params).unwrap();
    match solve(&spec, &expr, true) {
        SolveResult::Solved(inputs) => {
            let percent = inputs
                .iter()
                .find(|(name, _)| name == "percent")
                .map(|(_, v)| v.clone())
                .unwrap();
            assert!(matches!(percent, Value::Int(v) if (10..20).contains(&v)));
            assert_eq!(evaluate(&expr, &inputs), Some(true));
        }
        SolveResult::Unsatisfiable(reason) => panic!("should solve: {}", reason),
    }
    let expr = parse_condition("percent < 5 || percent > 95", &spec.params).unwrap();
    match solve(&spec, &expr, false) {
        SolveResult::Solved(inputs) => {
            assert_eq!(evaluate(&expr, &inputs), Some(false));
        }
        SolveResult::Unsatisfiable(reason) => panic!("should solve: {}", reason),
    }
}

#[test]
fn dead_branch_is_reported_not_invented() {
    let spec = parse_spec(DEAD_BRANCH_SPEC).unwrap();
    let plan = generate(&spec);
    let status = plan
        .branches
        .iter()
        .find(|b| b.name == "impossible window")
        .unwrap();
    assert!(status.taken_case.is_none());
    assert!(status.note.contains("no valid input"));
    assert!(plan.coverage_rate() < 1.0);
}

#[test]
fn reports_escape_and_agree() {
    let spec = parse_spec(DISCOUNT_SPEC).unwrap();
    let plan = generate(&spec);
    let markdown = markdown_report(&spec, &plan);
    let html = html_report(&spec, &plan);
    let json = json_report(&spec, &plan);
    assert!(markdown.contains("apply_discount"));
    assert!(html.contains("apply_discount"));
    assert!(!html.contains("<script"));
    let parsed = testforge::json::parse(&json).unwrap();
    let cases = parsed.get("cases").and_then(|v| v.as_arr()).unwrap();
    assert_eq!(cases.len(), plan.cases.len());
}

#[test]
fn skeletons_carry_inputs_and_invariants() {
    let spec = parse_spec(DISCOUNT_SPEC).unwrap();
    let plan = generate(&spec);
    let rust = rust_skeleton(&spec, &plan);
    let ts = typescript_skeleton(&spec, &plan);
    let py = python_skeleton(&spec, &plan);
    assert!(rust.contains("#[test]"));
    assert!(rust.contains("invariant: result <= price"));
    assert!(ts.contains("node:test"));
    assert!(ts.contains("assert.throws"));
    assert!(py.contains("unittest.TestCase"));
    assert!(py.contains("assertRaises"));
}

#[test]
fn broken_specs_are_refused_with_all_problems() {
    let broken = r#"{"function":"f","params":[{"name":"x","type":"int","min":5,"max":1}],"branches":[{"name":"b","when":"y > 1"}]}"#;
    let problems = parse_spec(broken).unwrap_err();
    assert!(problems.len() >= 2, "{:?}", problems);
}

#[test]
fn example_files_parse() {
    for path in [
        "examples/apply_discount.json",
        "examples/validate_signup.json",
    ] {
        let text = std::fs::read_to_string(path).unwrap();
        let spec = parse_spec(&text).unwrap();
        let plan = generate(&spec);
        assert!(!plan.cases.is_empty());
    }
}

#[test]
fn declared_errors_override_nominal_and_invalid_boundary_outcomes() {
    use testforge::generate::Expected;
    let spec = parse_spec(r#"{
        "function":"check_flag","params":[{"name":"flag","type":"bool"}],
        "errors":[
            {"name":"blocked","when":"flag == true","error":"Blocked"},
            {"name":"shadowed","when":"flag == true","error":"Later"}
        ]
    }"#).unwrap();
    let plan = generate(&spec);
    let nominal: Vec<_> = plan.cases.iter()
        .filter(|c| c.inputs == spec.nominal_inputs())
        .collect();
    assert_eq!(nominal.len(), 1);
    assert_eq!(nominal[0].expected, Expected::Error("Blocked".into()));
    assert!(!nominal[0].covers.iter().any(|id| id == "happy:nominal"));
    assert!(plan.branches.iter().find(|b| b.name == "shadowed").unwrap().taken_case.is_none());
    assert!(plan.cases.iter().any(|c| c.expected == Expected::Returns));

    let discount = parse_spec(DISCOUNT_SPEC).unwrap();
    let plan = generate(&discount);
    let low = plan.cases.iter()
        .find(|c| c.covers.iter().any(|id| id == "boundary:price:below-min"))
        .unwrap();
    assert_eq!(low.expected, Expected::Error("ValueError".into()));
    assert!(low.covers.iter().any(|id| id == "error:negative price:taken"));
    for (i, case) in plan.cases.iter().enumerate() {
        assert!(plan.cases[..i].iter().all(|before| before.inputs != case.inputs));
    }
}

#[test]
fn pattern_examples_have_the_requested_length() {
    let spec = parse_spec(r#"{"function":"check","params":[
        {"name":"address","type":"string","pattern":"email","min_length":6,"max_length":6},
        {"name":"slug","type":"string","pattern":"slug","min_length":3,"max_length":3}
    ]}"#).unwrap();
    for param in &spec.params {
        assert!(param.violation(&param.nominal()).is_none());
        for len in 1..=24 {
            assert_eq!(param.string_of_length(len).len(), len);
        }
    }
}

#[test]
fn multiline_metadata_cannot_escape_skeleton_comments_or_strings() {
    let spec = parse_spec(r#"{
        "function":"check","params":[{"name":"flag","type":"bool"}],
        "returns":"bool\r\nNEXT_RETURN",
        "errors":[{"name":"no","when":"flag == false","error":"Bad {why} \"value\"\\\nNEXT_ERROR"}],
        "invariants":["valid\r\nNEXT_INVARIANT","continued\u2028NEXT_UNICODE"]
    }"#).unwrap();
    let mut plan = generate(&spec);
    plan.cases[0].name = "case \"quoted\"\nNEXT_NAME".into();
    plan.cases[0].rationale = "one\rNEXT_REASON".into();
    let rust = rust_skeleton(&spec, &plan);
    let ts = typescript_skeleton(&spec, &plan);
    let py = python_skeleton(&spec, &plan);
    for source in [&rust, &ts, &py] {
        assert!(source.contains("NEXT_INVARIANT"));
        assert!(source.contains("NEXT_ERROR"));
        assert!(!source.contains(['\r', '\u{2028}', '\u{2029}']));
        assert!(!source.lines().any(|s| s.trim_start().starts_with("NEXT_")));
    }
    assert!(rust.contains(r#""expected error: {}", "Bad {why}"#));
    assert!(ts.contains(r#"it("case \"quoted\"\nNEXT_NAME","#));
}
