use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use testforge::eval::{eval_passed, run_eval};
use testforge::generate::{generate, generate_three_way, Plan};
use testforge::model::{parse_spec, Spec};
use testforge::report::{html_report, json_report, markdown_report, summary_lines};
use testforge::sample::{DISCOUNT_SPEC, SIGNUP_SPEC};
use testforge::skeleton::{python_skeleton, rust_skeleton, typescript_skeleton};

fn usage() -> String {
    [
        "testforge - test case generator from a function spec",
        "",
        "Usage:",
        "  testforge demo",
        "  testforge eval",
        "  testforge plan --spec <file> [--format markdown|html|json] [--strength 2|3]",
        "  testforge generate --spec <file> --out <dir> [--lang rust|typescript|python|all] [--strength 2|3]",
        "",
        "Exit codes: 0 success, 1 evaluation failure, 2 refused spec or bad usage.",
    ]
    .join("\n")
}

// Consume each option exactly once, before reading a spec or touching outputs.
fn options<'a>(args: &'a [String], allowed: &[&str]) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut values = BTreeMap::new();
    for pair in args.chunks(2) {
        let flag = pair[0].as_str();
        if !allowed.contains(&flag) {
            return Err(format!("unexpected argument: {flag}"));
        }
        let Some(value) = pair.get(1).filter(|s| !s.trim().is_empty() && !s.starts_with("--")) else {
            return Err(format!("{flag} requires a value"));
        };
        if values.insert(flag, value.as_str()).is_some() {
            return Err(format!("duplicate option: {flag}"));
        }
    }
    Ok(values)
}

fn load_spec(path: &str) -> Result<testforge::model::Spec, ExitCode> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("cannot read {}: {}", path, error);
            return Err(ExitCode::from(2));
        }
    };
    match parse_spec(&text) {
        Ok(spec) => Ok(spec),
        Err(problems) => {
            eprintln!("spec refused, {} problems:", problems.len());
            for problem in &problems {
                eprintln!("  - {}", problem);
            }
            Err(ExitCode::from(2))
        }
    }
}

fn demo() -> ExitCode {
    for text in [DISCOUNT_SPEC, SIGNUP_SPEC] {
        let spec = parse_spec(text).expect("sample spec parses");
        let plan = generate(&spec);
        for line in summary_lines(&spec, &plan) {
            println!("{}", line);
        }
        println!();
        for case in plan.cases.iter().take(6) {
            let inputs: Vec<String> = case
                .inputs
                .iter()
                .map(|(name, value)| format!("{}={}", name, value.display()))
                .collect();
            println!(
                "  {} [{}] {} -> {}",
                case.id,
                case.category,
                inputs.join(", "),
                case.expected.text()
            );
        }
        println!("  ... {} cases total\n", plan.cases.len());
    }
    ExitCode::SUCCESS
}

fn eval() -> ExitCode {
    let gates = run_eval();
    for gate in &gates {
        println!(
            "{} {} - {}",
            if gate.passed { "PASS" } else { "FAIL" },
            gate.name,
            gate.detail
        );
    }
    if eval_passed(&gates) {
        println!("eval gates pass: {} of {}", gates.len(), gates.len());
        ExitCode::SUCCESS
    } else {
        println!("eval gates FAILED");
        ExitCode::from(1)
    }
}

fn load_plan(path: &str, args: &BTreeMap<&str, &str>) -> Result<(Spec, Plan), ExitCode> {
    let strength = args.get("--strength").copied().unwrap_or("2");
    if !matches!(strength, "2" | "3") {
        eprintln!("--strength must be 2 or 3");
        return Err(ExitCode::from(2));
    }
    let spec = load_spec(path)?;
    let plan = if strength == "3" {
        generate_three_way(&spec).map_err(|message| {
            eprintln!("{message}");
            ExitCode::from(2)
        })?
    } else {
        generate(&spec)
    };
    Ok((spec, plan))
}

fn plan_command(path: &str, format: &str, args: &BTreeMap<&str, &str>) -> ExitCode {
    let (spec, plan) = match load_plan(path, args) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    match format {
        "markdown" => print!("{}", markdown_report(&spec, &plan)),
        "html" => print!("{}", html_report(&spec, &plan)),
        "json" => print!("{}", json_report(&spec, &plan)),
        _ => unreachable!("format checked by run"),
    }
    ExitCode::SUCCESS
}

// A generated TypeScript basename can be a Windows device name even
// though the function itself is a valid identifier, e.g. NUL.test.ts.
fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "AUX" | "CON" | "NUL" | "PRN")
        || matches!(stem.as_bytes(), [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9'])
}

fn generate_command(path: &str, out_dir: &str, lang: &str, args: &BTreeMap<&str, &str>) -> ExitCode {
    let (spec, plan) = match load_plan(path, args) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let mut files: Vec<(String, String)> = vec![
        ("cases.json".to_string(), json_report(&spec, &plan)),
        ("coverage.md".to_string(), markdown_report(&spec, &plan)),
        ("coverage.html".to_string(), html_report(&spec, &plan)),
    ];
    if lang == "rust" || lang == "all" {
        files.push((
            format!("{}_tests.rs", spec.function),
            rust_skeleton(&spec, &plan),
        ));
    }
    if lang == "typescript" || lang == "all" {
        files.push((
            format!("{}.test.ts", spec.function),
            typescript_skeleton(&spec, &plan),
        ));
    }
    if lang == "python" || lang == "all" {
        files.push((
            format!("test_{}.py", spec.function),
            python_skeleton(&spec, &plan),
        ));
    }
    for (name, _) in &files {
        if reserved_name(name) {
            eprintln!("reserved output name: {name}");
            return ExitCode::from(2);
        }
    }
    if let Err(error) = std::fs::create_dir_all(out_dir) {
        eprintln!("cannot create {out_dir}: {error}");
        return ExitCode::from(2);
    }
    let root = Path::new(out_dir);
    // Check the whole set first so a collision at the last destination
    // doesn't leave a partial export. Include dangling symbolic links.
    for (name, _) in &files {
        let path = root.join(name);
        match path.symlink_metadata() {
            Ok(_) => {
                eprintln!("refusing to overwrite {}", path.display());
                return ExitCode::from(2);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!("cannot check {}: {}", path.display(), e);
                return ExitCode::from(2);
            }
        }
    }
    for (name, content) in &files {
        let path = root.join(name);
        // Enforce exclusivity again at open time, including after a race.
        let result = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(content.as_bytes()));
        if let Err(error) = result {
            eprintln!("cannot write {}: {}", path.display(), error);
            return ExitCode::from(2);
        }
        println!("wrote {}", path.display());
    }
    for line in summary_lines(&spec, &plan) {
        println!("{}", line);
    }
    ExitCode::SUCCESS
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err("missing command".into());
    };
    match cmd.as_str() {
        "demo" if rest.is_empty() => Ok(demo()),
        "eval" if rest.is_empty() => Ok(eval()),
        "plan" => {
            let args = options(rest, &["--spec", "--format", "--strength"])?;
            let path = args.get("--spec").ok_or("missing --spec <file>")?;
            let format = args.get("--format").copied().unwrap_or("markdown");
            if !matches!(format, "markdown" | "html" | "json") {
                return Err(format!("unknown format {format}"));
            }
            Ok(plan_command(path, format, &args))
        }
        "generate" => {
            let args = options(rest, &["--spec", "--out", "--lang", "--strength"])?;
            let path = args.get("--spec").ok_or("missing --spec <file>")?;
            let out = args.get("--out").ok_or("missing --out <dir>")?;
            let lang = args.get("--lang").copied().unwrap_or("all");
            if !matches!(lang, "rust" | "typescript" | "python" | "all") {
                return Err(format!("unknown language {lang}"));
            }
            Ok(generate_command(path, out, lang, &args))
        }
        _ => Err(format!("invalid command or arguments: {cmd}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args).unwrap_or_else(|message| {
        eprintln!("{message}\n\n{}", usage());
        ExitCode::from(2)
    })
}
