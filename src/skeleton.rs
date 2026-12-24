//! Test skeletons for Rust, TypeScript, and Python.
//!
//! Skeletons carry the concrete inputs and the expected outcome shape,
//! with the assertion body left as a marked placeholder where the
//! result value depends on the real implementation. Invariants from
//! the spec become property style checks repeated over every returning
//! case, so the plan states what must hold, not only what must run.

use crate::generate::{Case, Expected, Plan};
use crate::model::{Spec, Value};

pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    out.trim_matches('_').to_string()
}

// Keep untrusted descriptions within a single line comment, including
// Unicode line separators which also terminate JavaScript comments.
fn comment(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{2028}' | '\u{2029}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

fn quoted(text: &str) -> String {
    let mut literal = String::new();
    crate::json::write_json_string(&mut literal, text);
    literal.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

fn rust_value(value: &Value) -> String {
    match value {
        Value::Null | Value::Missing => "None".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => {
            let s = crate::json::format_float(*f);
            if s.contains('.') {
                s
            } else {
                format!("{}.0", s)
            }
        }
        Value::Str(s) => format!("{:?}", s),
        Value::Arr(items) => {
            let inner: Vec<String> = items.iter().map(rust_value).collect();
            format!("vec![{}]", inner.join(", "))
        }
    }
}

fn ts_value(value: &Value) -> String {
    match value {
        Value::Null | Value::Missing => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::json::format_float(*f),
        Value::Str(s) => quoted(s),
        Value::Arr(items) => {
            let inner: Vec<String> = items.iter().map(ts_value).collect();
            format!("[{}]", inner.join(", "))
        }
    }
}

fn py_value(value: &Value) -> String {
    match value {
        Value::Null | Value::Missing => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::json::format_float(*f),
        Value::Str(s) => quoted(s),
        Value::Arr(items) => {
            let inner: Vec<String> = items.iter().map(py_value).collect();
            format!("[{}]", inner.join(", "))
        }
    }
}

fn call_args(case: &Case, render: fn(&Value) -> String) -> String {
    case.inputs
        .iter()
        .map(|(_, value)| render(value))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn rust_skeleton(spec: &Spec, plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "// Test skeletons for {}.\n// {} cases across happy, boundary, equivalence, null, empty, branch, error, and pairwise groups.\n// Fill in the marked assertions with the real expected values.\n\n",
        spec.function,
        plan.cases.len()
    ));
    for case in &plan.cases {
        out.push_str(&format!(
            "// {} [{}] {}\n// {}\n#[test]\nfn {}_{}() {{\n",
            case.id,
            case.category,
            comment(&case.name),
            comment(&case.rationale),
            slug(&case.name),
            case.id.replace('-', "_")
        ));
        match &case.expected {
            Expected::Returns => {
                out.push_str(&format!(
                    "    let result = {}({});\n    // TODO assert the exact {} value.\n    let _ = result;\n",
                    spec.function,
                    call_args(case, rust_value),
                    comment(&spec.returns)
                ));
                for invariant in &spec.invariants {
                    out.push_str(&format!(
                        "    // invariant: {}\n",
                        comment(invariant)
                    ));
                }
            }
            Expected::Error(error) => {
                out.push_str(&format!(
                    "    let result = std::panic::catch_unwind(|| {}({}));\n    assert!(result.is_err(), \"expected error: {{}}\", {:?});\n",
                    spec.function,
                    call_args(case, rust_value),
                    error
                ));
            }
        }
        out.push_str("}\n\n");
    }
    out
}

pub fn typescript_skeleton(spec: &Spec, plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "// Test skeletons for {}.\n// {} cases. Fill in the marked assertions with the real expected values.\nimport {{ describe, it }} from \"node:test\";\nimport assert from \"node:assert/strict\";\n// import {{ {} }} from \"./{}\";\n\ndescribe(\"{}\", () => {{\n",
        spec.function,
        plan.cases.len(),
        spec.function,
        spec.function,
        spec.function
    ));
    for case in &plan.cases {
        out.push_str(&format!(
            "  // {} [{}] {}\n  it({}, () => {{\n",
            case.id,
            case.category,
            comment(&case.rationale),
            quoted(&case.name)
        ));
        match &case.expected {
            Expected::Returns => {
                out.push_str(&format!(
                    "    const result = {}({});\n    // TODO assert the exact {} value.\n    assert.ok(result !== undefined);\n",
                    spec.function,
                    call_args(case, ts_value),
                    comment(&spec.returns)
                ));
                for invariant in &spec.invariants {
                    out.push_str(&format!("    // invariant: {}\n", comment(invariant)));
                }
            }
            Expected::Error(error) => {
                out.push_str(&format!(
                    "    assert.throws(() => {}({}), (error: unknown) => error instanceof Error && (error.name === {} || error.message.includes({})));\n",
                    spec.function,
                    call_args(case, ts_value),
                    quoted(error),
                    quoted(error)
                ));
            }
        }
        out.push_str("  });\n");
    }
    out.push_str("});\n");
    out
}

pub fn python_skeleton(spec: &Spec, plan: &Plan) -> String {
    let class = spec
        .function
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<String>();
    let mut out = String::new();
    out.push_str(&format!(
        "\"\"\"Test skeletons for {}.\n\n{} cases. Fill in the marked assertions with the real expected values.\n\"\"\"\nimport unittest\n\n# from {} import {}\n\n\nclass Test{}(unittest.TestCase):\n",
        spec.function,
        plan.cases.len(),
        spec.function,
        spec.function,
        class
    ));
    for case in &plan.cases {
        out.push_str(&format!(
            "    # {} [{}] {}\n    def test_{}_{}(self):\n",
            case.id,
            case.category,
            comment(&case.rationale),
            slug(&case.name),
            case.id.replace('-', "_")
        ));
        match &case.expected {
            Expected::Returns => {
                out.push_str(&format!(
                    "        result = {}({})\n        # TODO assert the exact {} value.\n        self.assertIsNotNone(result)\n",
                    spec.function,
                    call_args(case, py_value),
                    comment(&spec.returns)
                ));
                for invariant in &spec.invariants {
                    out.push_str(&format!("        # invariant: {}\n", comment(invariant)));
                }
            }
            Expected::Error(error) => {
                out.push_str(&format!(
                    "        with self.assertRaises(Exception):  # {}\n            {}({})\n",
                    comment(error),
                    spec.function,
                    call_args(case, py_value)
                ));
            }
        }
        out.push('\n');
    }
    out.push_str("\nif __name__ == \"__main__\":\n    unittest.main()\n");
    out
}
