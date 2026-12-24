use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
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
    let text = match fs::read_to_string(path) {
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

fn plan_command(path: &str, format: &str) -> ExitCode {
    let spec = match load_spec(path) {
        Ok(spec) => spec,
        Err(code) => return code,
    };
    let plan = generate(&spec);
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

#[cfg(unix)]
fn linked(file: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() > 1)
}

#[cfg(windows)]
fn linked(file: &File) -> io::Result<bool> {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, RawHandle};

    // FILE_STANDARD_INFO from winbase.h. Canonical paths alone cannot
    // distinguish independent files from two hard links to the same file.
    #[repr(C)]
    #[derive(Default)]
    struct StandardInfo {
        allocation_size: i64,
        end_of_file: i64,
        links: u32,
        delete_pending: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(handle: RawHandle, class: i32, buffer: *mut c_void, size: u32) -> i32;
    }
    let mut info = StandardInfo::default();
    // SAFETY: the borrowed handle remains open and the buffer matches
    // FileStandardInfo (1) in FILE_INFO_BY_HANDLE_CLASS.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(), 1, (&mut info as *mut StandardInfo).cast(),
            std::mem::size_of::<StandardInfo>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.links > 1)
}

#[cfg(not(any(unix, windows)))]
fn linked(_: &File) -> io::Result<bool> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "cannot check file links"))
}

fn check_target(input: &Path, target: &Path) -> io::Result<()> {
    let metadata = match target.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    if !metadata.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected a regular output file"));
    }
    let resolved = target.canonicalize()?;
    let aliases_spec = resolved == input
        || (cfg!(windows) && resolved.as_os_str().eq_ignore_ascii_case(input.as_os_str()));
    if aliases_spec {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "output would replace the spec"));
    }
    // Check write permission without truncating a previous report.
    let file = File::options().read(true).write(true).open(target)?;
    if linked(&file)? {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "refusing hard-linked output"));
    }
    Ok(())
}

fn write_outputs(input: &Path, dir: &Path, files: &[(String, String)]) -> io::Result<()> {
    let spec = input.canonicalize()?;
    for (name, _) in files {
        if reserved_name(name) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("reserved output name: {name}")));
        }
    }
    fs::create_dir_all(dir)?;
    for (name, _) in files {
        let target = dir.join(name);
        check_target(&spec, &target).map_err(|e| {
            io::Error::new(e.kind(), format!("{}: {e}", target.display()))
        })?;
    }

    // Stage all bytes before replacing any existing report. Each rename
    // is atomic on the same filesystem, not a transaction across the set.
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result: io::Result<()> = (|| {
        for (i, (name, body)) in files.iter().enumerate() {
            let temp = dir.join(format!(".testforge-{}-{i}.tmp", std::process::id()));
            let mut file = File::options().create_new(true).write(true).open(&temp)?;
            staged.push((temp, dir.join(name)));
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
        }
        for (temp, target) in &staged {
            fs::rename(temp, target)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for (temp, _) in staged {
            let _ = fs::remove_file(temp);
        }
    }
    result
}

fn generate_command(path: &str, out_dir: &str, lang: &str) -> ExitCode {
    let spec = match load_spec(path) {
        Ok(spec) => spec,
        Err(code) => return code,
    };
    let plan = generate(&spec);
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
    let dir = Path::new(out_dir);
    if let Err(error) = write_outputs(Path::new(path), dir, &files) {
        eprintln!("cannot write outputs: {error}");
        return ExitCode::from(2);
    }
    for (name, _) in &files {
        println!("wrote {}", dir.join(name).display());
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
            let args = options(rest, &["--spec", "--format"])?;
            let path = args.get("--spec").ok_or("missing --spec <file>")?;
            let format = args.get("--format").copied().unwrap_or("markdown");
            if !matches!(format, "markdown" | "html" | "json") {
                return Err(format!("unknown format {format}"));
            }
            Ok(plan_command(path, format))
        }
        "generate" => {
            let args = options(rest, &["--spec", "--out", "--lang"])?;
            let path = args.get("--spec").ok_or("missing --spec <file>")?;
            let out = args.get("--out").ok_or("missing --out <dir>")?;
            let lang = args.get("--lang").copied().unwrap_or("all");
            if !matches!(lang, "rust" | "typescript" | "python" | "all") {
                return Err(format!("unknown language {lang}"));
            }
            Ok(generate_command(path, out, lang))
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
