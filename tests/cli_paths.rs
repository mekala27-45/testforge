use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SPEC: &str = include_str!("../examples/apply_discount.json");

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("testforge-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("spec.json"), SPEC).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], code: i32) {
        let result = Command::new(env!("CARGO_BIN_EXE_testforge"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?}: {}", String::from_utf8_lossy(&result.stderr));
        if code == 2 {
            assert!(result.stdout.is_empty(), "unexpected output for {args:?}");
            assert!(!result.stderr.is_empty());
        }
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn invalid_arguments_never_select_an_implicit_default() {
    let f = Fixture::new("args");
    for args in [
        &["plan", "--spec", "spec.json", "--format"][..],
        &["plan", "--spec", "spec.json", "--lang", "rust"],
        &["plan", "--spec", "spec.json", "--spec", "spec.json"],
        &["generate", "--spec", "spec.json", "--out", "out", "--lang"],
        &["generate", "--spec", "spec.json", "--out", "--lang", "rust"],
        &["generate", "--spec", "spec.json", "--out", "out", "--out", "other"],
        &["generate", "--spec", "spec.json", "--out", "out", "--lnag", "rust"],
        &["generate", "--spec", "spec.json", "--out", " "],
        &["generate", "--spec", "spec.json", "--out", "out", "--lang", "perl"],
        &["demo", "--out", "out"],
        &["eval", "typo"],
    ] {
        f.run(args, 2);
    }
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), 1);
}

#[test]
fn spec_and_late_destination_conflicts_preserve_previous_files() {
    let f = Fixture::new("collision");
    fs::write(f.0.join("cases.json"), SPEC).unwrap();
    f.run(&["generate", "--spec", "./cases.json", "--out", "."], 2);
    assert_eq!(f.read("cases.json"), SPEC);
    fs::write(f.0.join("test_apply_discount.py"), SPEC).unwrap();
    f.run(&["generate", "--spec", "test_apply_discount.py", "--out", "./"], 2);
    assert_eq!(f.read("test_apply_discount.py"), SPEC);
    fs::create_dir(f.0.join("coverage.html")).unwrap();
    f.run(&["generate", "--spec", "spec.json", "--out", "."], 2);
    assert_eq!(f.read("cases.json"), SPEC);
    assert!(!f.0.join("coverage.md").exists());
}

#[cfg(any(unix, windows))]
#[test]
fn hard_links_cannot_alias_input_or_another_report() {
    let f = Fixture::new("links");
    let last = f.0.join("test_apply_discount.py");
    fs::hard_link(f.0.join("spec.json"), &last).unwrap();
    f.run(&["generate", "--spec", "spec.json", "--out", "."], 2);
    assert_eq!(f.read("spec.json"), SPEC);
    fs::remove_file(&last).unwrap();
    fs::write(&last, "keep").unwrap();
    fs::hard_link(f.0.join("test_apply_discount.py"), f.0.join("coverage.md")).unwrap();
    f.run(&["generate", "--spec", "spec.json", "--out", "."], 2);
    assert_eq!(f.read("coverage.md"), "keep");
    assert!(!f.0.join("cases.json").exists());
}

#[cfg(unix)]
#[test]
fn refuse_dangling_links_and_spec_symlinks_to_an_output() {
    let f = Fixture::new("symlinks");
    let path = f.0.join("coverage.html");
    std::os::unix::fs::symlink("elsewhere", &path).unwrap();
    f.run(&["generate", "--spec", "spec.json", "--out", "."], 2);
    assert!(!f.0.join("elsewhere").exists());
    fs::remove_file(&path).unwrap();
    fs::write(&path, SPEC).unwrap();
    std::os::unix::fs::symlink("coverage.html", f.0.join("via-link")).unwrap();
    f.run(&["generate", "--spec", "via-link", "--out", "."], 2);
    assert_eq!(f.read("coverage.html"), SPEC);
    assert!(!f.0.join("cases.json").exists());
}

#[test]
fn refuse_reserved_filenames_only_when_selected() {
    let f = Fixture::new("reserved");
    fs::write(f.0.join("spec.json"), SPEC.replace("apply_discount", "NuL")).unwrap();
    f.run(&["generate", "--spec", "spec.json", "--out", "out"], 2);
    assert!(!f.0.join("out").exists());
    f.run(&["generate", "--lang", "python", "--spec", "spec.json", "--out", "out"], 0);
    assert!(f.0.join("out/test_NuL.py").is_file());
}

#[test]
fn a_retry_never_replaces_an_edited_skeleton() {
    let f = Fixture::new("retry");
    f.run(&["plan", "--format", "json", "--spec", "spec.json"], 0);
    let args = ["generate", "--spec", "spec.json", "--out", "out"];
    f.run(&args, 0);
    fs::write(f.0.join("out/test_apply_discount.py"), "edited").unwrap();
    fs::remove_file(f.0.join("out/cases.json")).unwrap();
    f.run(&args, 2);
    assert_eq!(f.read("out/test_apply_discount.py"), "edited");
    assert!(!f.0.join("out/cases.json").exists());
}
