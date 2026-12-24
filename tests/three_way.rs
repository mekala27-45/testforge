use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use testforge::json::{parse, Json};

const BOOLS: &str = r#"{
    "function": "toggle",
    "params": [
        {"name":"a","type":"bool"},
        {"name":"b","type":"bool","nullable":true},
        {"name":"c","type":"bool"}
    ],
    "errors":[{"name":"denied","when":"a == false","error":"Denied"}]
}"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str, spec: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tf-three-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("spec.json"), spec).unwrap();
        Self(dir)
    }

    fn run(&self, cmd: &str, args: &[&str], code: i32) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_testforge"))
            .current_dir(&self.0)
            .args([cmd, "--spec", "spec.json"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{cmd} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if code == 2 {
            assert!(output.stdout.is_empty());
            assert!(!output.stderr.is_empty());
        }
        String::from_utf8(output.stdout).unwrap()
    }

    fn triples(&self) -> String {
        self.run("plan", &["--strength", "3", "--format", "json"], 0)
    }

    fn refuse(&self, flags: &[&str]) {
        self.run("plan", flags, 2);
        let mut args = vec!["--out", "out"];
        args.extend_from_slice(flags);
        self.run("generate", &args, 2);
        assert_eq!(fs::read_dir(&self.0).unwrap().count(), 1);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bools() -> Vec<Json> {
    vec![Json::Bool(false), Json::Bool(true)]
}

fn labels(names: &[&str]) -> Vec<Json> {
    names.iter().map(|s| Json::Str((*s).into())).collect()
}

// Reconstruct every obligation directly from the fixture domains. Cases
// merged into earlier categories count too. Missing and null inputs do not.
fn check_projections(report: &Json, domains: &[(&str, Vec<Json>)], total: i64) {
    let cases = report.get("cases").unwrap().as_arr().unwrap();
    let mut seen = BTreeSet::new();
    let inputs: Vec<_> = cases
        .iter()
        .map(|case| case.get("inputs").unwrap())
        .filter(|row| {
            assert!(seen.insert(row.to_string_pretty()), "duplicate inputs");
            domains.iter().all(|(name, values)| {
                row.get(name).is_some_and(|value| values.contains(value))
            })
        })
        .collect();

    let item = report.get("coverage").unwrap().as_arr().unwrap().iter()
        .find(|item| item.get("id").unwrap().as_str() == Some("three-way:triples")).unwrap();
    let ids = item.get("covered_by").unwrap().as_arr().unwrap();
    assert!(!ids.is_empty());
    let witnesses: Vec<_> = ids.iter().map(|id| {
        let case = cases.iter().find(|c| c.get("id") == Some(id)).unwrap();
        let row = case.get("inputs").unwrap();
        assert!(inputs.contains(&row), "invalid witness {id:?}");
        row
    }).collect();
    let mut verified = 0;
    for (i, (a, xs)) in domains.iter().enumerate() {
        for (j, (b, ys)) in domains.iter().enumerate().skip(i + 1) {
            for (c, zs) in &domains[j + 1..] {
                for x in xs {
                    for y in ys {
                        for z in zs {
                            assert!(
                                witnesses.iter().any(|row| {
                                    row.get(a) == Some(x)
                                        && row.get(b) == Some(y)
                                        && row.get(c) == Some(z)
                                }),
                                "missing {a}={x:?}, {b}={y:?}, {c}={z:?}"
                            );
                            verified += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(verified, total);
    let stats = report.get("three_way").unwrap();
    assert_eq!(stats.get("covered"), Some(&Json::Int(verified)));
    assert_eq!(stats.get("total"), Some(&Json::Int(total)));
}

#[test]
fn pairwise_is_the_default_and_three_way_reports_agree() {
    let f = Fixture::new("bools", BOOLS);
    let default = f.run("plan", &["--format", "json"], 0);
    let pairs = f.run("plan", &["--format", "json", "--strength", "2"], 0);
    assert_eq!(pairs, default);
    assert!(parse(&pairs).unwrap().get("three_way").is_none());
    f.run("generate", &["--out", "pairs", "--strength", "2"], 0);
    assert_eq!(
        fs::read_to_string(f.0.join("pairs/cases.json")).unwrap(),
        pairs
    );

    let json = f.triples();
    assert_eq!(json, f.triples());
    let plan = parse(&json).unwrap();
    check_projections(&plan, &[("a", bools()), ("b", bools()), ("c", bools())], 8);
    for case in plan.get("cases").unwrap().as_arr().unwrap() {
        if case.get("inputs").unwrap().get("a") == Some(&Json::Bool(false)) {
            assert_eq!(case.get("expected").unwrap().as_str(), Some("error: Denied"));
        }
    }
    let stdout = f.run("generate", &["--strength", "3", "--out", "three"], 0);
    let out = f.0.join("three");
    assert_eq!(fs::read_to_string(out.join("cases.json")).unwrap(), json);
    let summary = "three-way triples: 8 of 8";
    assert!(stdout.contains(summary));
    for name in ["coverage.md", "coverage.html"] {
        assert!(fs::read_to_string(out.join(name)).unwrap().contains(summary));
    }
}

#[test]
fn mixed_domains_count_each_column_triple_and_sample_four_enum_values() {
    let f = Fixture::new("mixed", r#"{
        "function":"configure",
        "params":[
            {"name":"a","type":"bool"},
            {"name":"b","type":"bool"},
            {"name":"c","type":"enum","values":["x","y","z"]},
            {"name":"d","type":"enum","values":["one","two","three","four","five"]}
        ]
    }"#);
    let domains = [
        ("a", bools()),
        ("b", bools()),
        ("c", labels(&["x", "y", "z"])),
        ("d", labels(&["one", "two", "three", "four"])),
    ];
    check_projections(&parse(&f.triples()).unwrap(), &domains, 76);
}

#[test]
fn a_single_valid_combination_can_reuse_an_existing_case() {
    let f = Fixture::new("single", r#"{
        "function":"fixed",
        "params":[
            {"name":"a","type":"enum","values":["only"]},
            {"name":"b","type":"enum","values":["only"]},
            {"name":"c","type":"enum","values":["only"]}
        ]
    }"#);
    let domains = ["a", "b", "c"].map(|name| (name, labels(&["only"])));
    check_projections(&parse(&f.triples()).unwrap(), &domains, 1);
}

fn flags(count: usize) -> String {
    let params = (0..count)
        .map(|i| format!(r#"{{"name":"p{i}","type":"bool"}}"#))
        .collect::<Vec<_>>();
    format!(r#"{{"function":"flags","params":[{}]}}"#, params.join(","))
}

#[test]
fn six_parameters_cover_all_twenty_column_triples() {
    let f = Fixture::new("six", &flags(6));
    let domains = ["p0", "p1", "p2", "p3", "p4", "p5"].map(|name| (name, bools()));
    check_projections(&parse(&f.triples()).unwrap(), &domains, 160);
}

#[test]
fn six_four_value_enums_cover_the_full_supported_domain() {
    let names = ["p0", "p1", "p2", "p3", "p4", "p5"];
    let params = names.map(|name| format!(
        r#"{{"name":"{name}","type":"enum","values":["a","b","c","d"]}}"#
    )).join(",");
    let text = format!(r#"{{"function":"options","params":[{params}]}}"#);
    let f = Fixture::new("wide", &text);
    let domains = names.map(|name| (name, labels(&["a", "b", "c", "d"])));
    check_projections(&parse(&f.triples()).unwrap(), &domains, 1280);
}

#[test]
fn unsupported_strengths_and_domains_fail_before_creating_outputs() {
    let f = Fixture::new("invalid", BOOLS);
    f.refuse(&["--strength"]);
    f.refuse(&["--strength", "1"]);
    f.refuse(&["--strength", "4"]);
    f.refuse(&["--strength", "three"]);
    f.refuse(&["--strength", "2", "--strength", "3"]);
    for count in [2, 7] {
        fs::write(f.0.join("spec.json"), flags(count)).unwrap();
        f.refuse(&["--strength", "3"]);
    }
    let impossible = r#"{
        "function":"check",
        "params":[
            {"name":"a","type":"bool"},
            {"name":"b","type":"bool"},
            {"name":"c","type":"string","pattern":"email","max_length":3}
        ]
    }"#;
    fs::write(f.0.join("spec.json"), impossible).unwrap();
    f.refuse(&["--strength", "3"]);
}
