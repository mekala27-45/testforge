use std::{fs, process::Command};
use testforge::sample::DISCOUNT_SPEC;

#[test]
fn generate_checks_every_destination_before_writing() {
    let root = std::env::temp_dir().join(format!("testforge-refuse-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for mode in ["spec", "existing", "hardlink", "fresh"] {
        let out = root.join(mode);
        fs::create_dir(&out).unwrap();
        let spec = if mode == "spec" {
            out.join("cases.json")
        } else {
            root.join(format!("{mode}.json"))
        };
        fs::write(&spec, DISCOUNT_SPEC).unwrap();
        let last = out.join("test_apply_discount.py");
        match mode {
            "hardlink" => fs::hard_link(&spec, &last).unwrap(),
            "existing" => fs::write(&last, "keep me").unwrap(),
            _ => {}
        }
        let result = Command::new(env!("CARGO_BIN_EXE_testforge"))
            .args(["generate", "--spec"])
            .arg(&spec)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        assert_eq!(fs::read_to_string(&spec).unwrap(), DISCOUNT_SPEC);
        if mode == "fresh" {
            assert!(result.status.success(), "{result:?}");
            assert_eq!(fs::read_dir(&out).unwrap().count(), 6);
            assert!(fs::read_to_string(last).unwrap().contains("apply_discount"));
            continue;
        }
        assert_eq!(result.status.code(), Some(2), "{mode}: {result:?}");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "{mode}");
        if mode != "spec" {
            let expected = if mode == "existing" { "keep me" } else { DISCOUNT_SPEC };
            assert_eq!(fs::read_to_string(last).unwrap(), expected);
        }
    }
    fs::remove_dir_all(root).unwrap();
}
