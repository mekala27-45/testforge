//! Emit a compact JSON array of the three bundled plans for offline use.
use testforge::generate::{generate, generate_three_way};
use testforge::json::{parse, Json};
use testforge::model::parse_spec;
use testforge::report::json_report;
use testforge::sample::{DEAD_BRANCH_SPEC, DISCOUNT_SPEC, SIGNUP_SPEC};

fn pair(covered: usize, total: usize) -> Json {
    Json::Arr(vec![Json::Int(covered as i64), Json::Int(total as i64)])
}

fn compact(value: &Json) -> String {
    // JSON string literals never span physical lines. Escape '<' for HTML.
    value.to_string_pretty().lines().map(str::trim).collect::<String>()
        .replace('<', "\\u003c")
}

pub fn presets() -> String {
    render(&[DISCOUNT_SPEC, SIGNUP_SPEC, DEAD_BRANCH_SPEC], false)
}

pub fn three_way_presets() -> String {
    render(&[DISCOUNT_SPEC, SIGNUP_SPEC], true)
}

fn render(sources: &[&str], three_way: bool) -> String {
    let mut snapshots = Vec::new();
    for source in sources {
        let spec = parse_spec(source).unwrap();
        let plan = if three_way { generate_three_way(&spec).unwrap() } else { generate(&spec) };
        let report = parse(&json_report(&spec, &plan)).unwrap();
        let cases = report.get("cases").unwrap().as_arr().unwrap();
        let rows = cases.iter().map(compact).collect::<Vec<_>>().join(",\n");
        let covered = plan.coverage.iter().filter(|i| !i.covered_by.is_empty()).count();
        let killed = plan.mutants.iter().filter(|m| m.killed_by.is_some()).count();
        let mut fields = vec![
            ("name".into(), Json::Str(spec.function.clone())),
            ("params".into(), Json::Arr(spec.params.iter()
                .map(|p| Json::Str(p.name.clone())).collect())),
            ("items".into(), pair(covered, plan.coverage.len())),
            ("pairs".into(), pair(plan.pairwise_covered, plan.pairwise_pairs)),
            ("mutants".into(), pair(killed, plan.mutants.len())),
            ("branches".into(), report.get("branches").unwrap().clone()),
        ];
        if let Some(stats) = &plan.three_way {
            fields.push(("triples".into(), pair(stats.covered, stats.total)));
            fields.push(("baseline".into(), Json::Int(stats.baseline as i64)));
        }
        let summary = Json::Obj(fields);
        snapshots.push(format!("{{\"summary\":{},\"cases\":[\n{rows}\n]}}", compact(&summary)));
    }
    format!("[\n{}\n]", snapshots.join(",\n"))
}

fn main() {
    let plans = match std::env::args().nth(1).as_deref() {
        None => presets(),
        Some("--three-way") => three_way_presets(),
        _ => panic!("usage: cargo run --example demo_data [-- --three-way]"),
    };
    println!("{plans}");
}
