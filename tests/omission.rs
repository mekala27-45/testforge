use testforge::generate::generate;
use testforge::json::{parse, Json};
use testforge::model::parse_spec;
use testforge::report::json_report;
use testforge::skeleton::{python_skeleton, rust_skeleton, typescript_skeleton};

const SPEC: &str = r#"{
    "function": "choose",
    "params": [
        {"name":"a", "type":"bool"},
        {"name":"b", "type":"bool", "nullable":true},
        {"name":"c", "type":"bool"}
    ]
}"#;

#[test]
fn json_preserves_missing_keys_and_explicit_null_across_all_cases() {
    let spec = parse_spec(SPEC).unwrap();
    let plan = generate(&spec);
    let report = parse(&json_report(&spec, &plan)).unwrap();
    let cases = report.get("cases").unwrap().as_arr().unwrap();
    let mut absent = 0;
    let mut nulls = 0;
    for row in cases {
        let inputs = row.get("inputs").unwrap();
        let omitted = row.get("omitted").unwrap().as_arr().unwrap();
        for key in ["a", "b", "c"] {
            let missing = omitted.contains(&Json::Str(key.to_string()));
            assert_eq!(inputs.get(key).is_none(), missing);
            if missing {
                absent += 1;
                assert!(row.get("expected").unwrap().as_str().unwrap().starts_with("error:"));
            }
        }
        if inputs.get("b") == Some(&Json::Null) {
            nulls += 1;
            assert_eq!(row.get("expected").unwrap().as_str(), Some("returns a value"));
        }
    }
    assert_eq!(absent, 3);
    assert!(nulls > 0);
}

#[test]
fn omissions_preserve_other_positions_and_never_reuse_the_null_call() {
    let spec = parse_spec(SPEC).unwrap();
    let plan = generate(&spec);
    let ts = typescript_skeleton(&spec, &plan);
    assert!(ts.contains("choose(true, null, true)"));
    assert!(ts.contains("choose(undefined, true, true)"));
    assert!(ts.contains("choose(true, undefined, true)"));
    assert!(ts.contains("choose(true, true)"));

    let py = python_skeleton(&spec, &plan);
    assert!(py.contains("choose(True, None, True)"));
    assert!(py.contains(r#"choose(**{"a": True, "c": True})"#));
    assert_eq!(py.matches("self.assertRaises(TypeError)").count(), 3);

    let rust = rust_skeleton(&spec, &plan);
    assert_eq!(rust.matches("choose(true, None, true)").count(), 1);
    assert!(rust.contains("choose(true, Some(true), true)"));
    assert!(!rust.contains("choose(None,"));
    assert!(rust.contains("test invalid null for a at the request boundary"));
    assert!(rust.contains("test invalid null for c at the request boundary"));
    assert_eq!(rust.matches("#[ignore").count(), 5);
    assert!(rust.contains("test omission of b at the request boundary"));
}

#[test]
fn an_omitted_only_argument_needs_an_empty_call() {
    let spec = parse_spec(r#"{
        "function":"flag", "params":[{"name":"present","type":"bool","nullable":true}]
    }"#).unwrap();
    let plan = generate(&spec);
    let ts = typescript_skeleton(&spec, &plan);
    assert!(ts.contains("flag()"));
    assert!(ts.contains("flag(null)"));
    assert!(python_skeleton(&spec, &plan).contains("flag(**{})"));
}
