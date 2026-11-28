use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn call(home: &Path, args: &[&str]) -> Output {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    Command::new(bin)
        .args(["--home", home.to_str().expect("utf8"), "--json"])
        .args(args)
        .output()
        .expect("run hanlin")
}

fn attempt(home: &Path, cwd: &Path, form: &str, verify: bool) -> Output {
    let mut args = vec![
        "commission",
        "--formation",
        form,
        "--goal",
        "reserve",
        "--cwd",
        cwd.to_str().expect("utf8"),
        "--template",
        "solo",
        "--seat",
        "verifier",
        "--summary",
        "bad",
    ];
    if verify {
        args.push("--verify");
    }
    call(home, &args)
}

#[test]
fn reserve() {
    let dir = tempdir().expect("tempdir");
    let (home, work) = (dir.path().join("state"), dir.path().join("work"));
    fs::create_dir_all(&work).expect("work");

    let setup = call(
        &home,
        &[
            "template",
            "set",
            "--name",
            "solo",
            "--supply",
            "agy:gemini-4-argon-medium",
        ],
    );
    assert!(setup.status.success());
    let fresh = fs::read(home.join("ledger.json")).expect("ledger");

    for verify in [true, false] {
        let out = attempt(&home, &work, "f-fresh", verify);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("policy:"));
        assert_eq!(fs::read(home.join("ledger.json")).expect("after"), fresh);
    }

    let created = call(
        &home,
        &[
            "formation",
            "create",
            "--id",
            "f-open",
            "--goal",
            "open",
            "--seat",
            "alpha:author",
        ],
    );
    assert!(created.status.success());
    let existing = fs::read(home.join("ledger.json")).expect("existing");

    for verify in [true, false] {
        let out = attempt(&home, &work, "f-open", verify);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("policy:"));
        assert_eq!(fs::read(home.join("ledger.json")).expect("same"), existing);
    }
}
