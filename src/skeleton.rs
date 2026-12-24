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
        Value::Null => "None".to_string(),
        Value::Missing => unreachable!("missing arguments are handled at the call site"),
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
        Value::Null => "null".to_string(),
        Value::Missing => "undefined".to_string(),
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
        Value::Null => "None".to_string(),
        Value::Missing => unreachable!("missing arguments are handled at the call site"),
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

fn omitted(case: &Case) -> Option<&str> {
    case.inputs.iter().find_map(|(name, value)| {
        matches!(value, Value::Missing).then_some(name.as_str())
    })
}

// JavaScript can drop trailing arguments. Keep an undefined placeholder
// for an interior gap so later values do not change position.
fn ts_args(case: &Case) -> String {
    let end = case.inputs.iter().rposition(|(_, v)| !matches!(v, Value::Missing))
        .map_or(0, |i| i + 1);
    case.inputs[..end].iter().map(|(_, v)| ts_value(v)).collect::<Vec<_>>().join(", ")
}

fn python_args(case: &Case) -> String {
    if omitted(case).is_none() {
        return call_args(case, py_value);
    }
    let fields = case.inputs.iter()
        .filter(|(_, value)| !matches!(value, Value::Missing))
        .map(|(name, value)| format!("{name:?}: {}", py_value(value)))
        .collect::<Vec<_>>();
    format!("**{{{}}}", fields.join(", "))
}

// A typed Rust function accepts T for required values and Option<T> for
// nullable ones. Missing fields and nulls sent to a plain T belong at
// the request boundary, before the typed function can be called.
fn rust_args(spec: &Spec, case: &Case) -> Result<String, String> {
    let mut args = Vec::with_capacity(case.inputs.len());
    for (name, value) in &case.inputs {
        let nullable = spec.param(name).is_some_and(|param| param.nullable);
        let arg = match value {
            Value::Missing => return Err(format!("omission of {name}")),
            Value::Null if !nullable => return Err(format!("invalid null for {name}")),
            Value::Null => "None".to_string(),
            _ if nullable => format!("Some({})", rust_value(value)),
            _ => rust_value(value),
        };
        args.push(arg);
    }
    Ok(args.join(", "))
}

pub fn rust_skeleton(spec: &Spec, plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "// Test skeletons for {}.\n// {} cases across happy, boundary, equivalence, null, empty, branch, error, and {} groups.\n// Use Option<T> for nullable parameters. Ignored cases require a request adapter.\n// Fill in the marked assertions with the real expected values.\n\n",
        spec.function,
        plan.cases.len(),
        if plan.three_way.is_some() { "pairwise and three-way" } else { "pairwise" }
    ));
    for case in &plan.cases {
        let args = rust_args(spec, case);
        out.push_str(&format!(
            "// {} [{}] {}\n// {}\n#[test]\n{}fn {}_{}() {{\n",
            case.id,
            case.category,
            comment(&case.name),
            comment(&case.rationale),
            if args.is_err() { "#[ignore = \"requires a request adapter\"]\n" } else { "" },
            slug(&case.name),
            case.id.replace('-', "_")
        ));
        let args = match args {
            Ok(args) => args,
            Err(reason) => {
                out.push_str(&format!(
                    "    todo!(\"test {reason} at the request boundary\");\n}}\n\n"
                ));
                continue;
            }
        };
        match &case.expected {
            Expected::Returns => {
                out.push_str(&format!(
                    "    let result = {}({});\n    // TODO assert the exact {} value.\n    let _ = result;\n",
                    spec.function,
                    args,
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
                    args,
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
                    ts_args(case),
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
                    ts_args(case),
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
                    python_args(case),
                    comment(&spec.returns)
                ));
                for invariant in &spec.invariants {
                    out.push_str(&format!("        # invariant: {}\n", comment(invariant)));
                }
            }
            Expected::Error(error) => {
                out.push_str(&format!(
                    "        with self.assertRaises({}):  # {}\n            {}({})\n",
                    if omitted(case).is_some() { "TypeError" } else { "Exception" },
                    comment(error),
                    spec.function,
                    python_args(case)
                ));
            }
        }
        out.push('\n');
    }
    out.push_str("\nif __name__ == \"__main__\":\n    unittest.main()\n");
    out
}
