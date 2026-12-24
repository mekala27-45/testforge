use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use testforge::eval::{eval_passed, run_eval};
use testforge::generate::generate;
use testforge::model::parse_spec;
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
        "  testforge plan --spec <file> [--format markdown|html|json]",
        "  testforge generate --spec <file> --out <dir> [--lang rust|typescript|python|all]",
        "",
        "Exit codes: 0 success, 1 evaluation failure, 2 refused spec or bad usage.",
    ]
    .join("\n")
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
}

fn load_spec(args: &[String]) -> Result<testforge::model::Spec, ExitCode> {
    let path = match arg_value(args, "--spec") {
        Some(path) => path,
        None => {
            eprintln!("missing --spec <file>\n\n{}", usage());
            return Err(ExitCode::from(2));
        }
    };
    let text = match std::fs::read_to_string(&path) {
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

fn plan_command(args: &[String]) -> ExitCode {
    let spec = match load_spec(args) {
        Ok(spec) => spec,
        Err(code) => return code,
    };
    let plan = generate(&spec);
    let format = arg_value(args, "--format").unwrap_or_else(|| "markdown".to_string());
    match format.as_str() {
        "markdown" => print!("{}", markdown_report(&spec, &plan)),
        "html" => print!("{}", html_report(&spec, &plan)),
        "json" => print!("{}", json_report(&spec, &plan)),
        other => {
            eprintln!("unknown format {}", other);
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn generate_command(args: &[String]) -> ExitCode {
    let spec = match load_spec(args) {
        Ok(spec) => spec,
        Err(code) => return code,
    };
    let out_dir = match arg_value(args, "--out") {
        Some(dir) => dir,
        None => {
            eprintln!("missing --out <dir>\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    let lang = arg_value(args, "--lang").unwrap_or_else(|| "all".to_string());
    if !["rust", "typescript", "python", "all"].contains(&lang.as_str()) {
        eprintln!("unknown lang {}", lang);
        return ExitCode::from(2);
    }
    let plan = generate(&spec);
    if let Err(error) = std::fs::create_dir_all(&out_dir) {
        eprintln!("cannot create {}: {}", out_dir, error);
        return ExitCode::from(2);
    }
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
    let root = Path::new(&out_dir);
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("demo") => demo(),
        Some("eval") => eval(),
        Some("plan") => plan_command(&args),
        Some("generate") => generate_command(&args),
        _ => {
            println!("{}", usage());
            ExitCode::from(2)
        }
    }
}
