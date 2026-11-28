use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn call(home: &Path, args: &[&str]) -> Output {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    Command::new(bin)
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .output()
        .expect("spawn hanlin")
}

fn trycomm(home: &Path, cwd: &Path, tpl: &str) -> Output {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    Command::new(bin)
        .args(["--home", home.to_str().expect("utf8"), "--json"])
        .args(["commission", "--formation", "f1", "--goal", "g", "--cwd"])
        .arg(cwd)
        .args(["--template", tpl, "--summary", "s"])
        .output()
        .expect("spawn hanlin")
}

fn checkerr(out: Output, needle: &str) {
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains(needle));
}

fn run(home: &Path, args: &[&str]) -> Value {
    let out = call(home, args);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("json")
}

#[test]
fn workflow() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path();

    let tpl = run(
        home,
        &[
            "template",
            "set",
            "--name",
            "scholar",
            "--summary",
            "core pool",
            "--supply",
            "agy:gemini-4-hydrogen-high",
            "--supply",
            "codex:gpt-6.2-sol",
        ],
    );
    assert_eq!(tpl["name"], "scholar");

    run(
        home,
        &[
            "formation",
            "create",
            "--id",
            "alpha",
            "--goal",
            "deliver m1",
            "--seat",
            "author:author",
            "--seat",
            "verifier:verifier",
        ],
    );

    let b1 = run(
        home,
        &[
            "seat",
            "bind",
            "--formation",
            "alpha",
            "--seat",
            "author",
            "--worker",
            "w-author",
            "--template",
            "scholar",
            "--entry",
            "agy-acp",
        ],
    );
    let bid1 = b1["id"].as_u64().expect("id").to_string();

    let ob1 = run(
        home,
        &[
            "obligation",
            "assign",
            "--formation",
            "alpha",
            "--seat",
            "author",
            "--duty",
            "implement",
            "--summary",
            "build store",
        ],
    );
    let oid1 = ob1["id"].as_u64().expect("oid").to_string();

    run(
        home,
        &[
            "obligation",
            "submit",
            "--obligation",
            &oid1,
            "--binding",
            &bid1,
            "--artifact",
            "commit:111",
        ],
    );

    let ob2 = run(
        home,
        &[
            "obligation",
            "assign",
            "--formation",
            "alpha",
            "--seat",
            "verifier",
            "--duty",
            "verify",
            "--summary",
            "audit commit:111",
            "--against",
            &oid1,
        ],
    );
    let oid2 = ob2["id"].as_u64().expect("oid2").to_string();

    let b2 = run(
        home,
        &[
            "seat",
            "bind",
            "--formation",
            "alpha",
            "--seat",
            "verifier",
            "--worker",
            "w-verifier",
            "--template",
            "scholar",
            "--entry",
            "codex-app",
        ],
    );
    assert_eq!(b2["snapshot"]["vendor"], "codex");
    let bid2 = b2["id"].as_u64().expect("id2").to_string();

    run(
        home,
        &[
            "obligation",
            "judge",
            "--obligation",
            &oid2,
            "--binding",
            &bid2,
            "--approved",
            "true",
            "--detail",
            "all invariants hold",
        ],
    );

    let closed = run(home, &["formation", "close", "--id", "alpha"]);
    assert_eq!(closed["status"], "closed");
}

#[test]
fn preflight() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path().join("state");
    let work = dir.path().join("work");
    fs::create_dir_all(&work).expect("work");
    let cwd = work.to_str().expect("utf8");
    let missing = dir.path().join("missing");

    let out = call(
        &home,
        &[
            "serve",
            "--formation",
            "f1",
            "--cwd",
            missing.to_str().expect("utf8"),
            "--template",
            "ghost",
        ],
    );
    checkerr(out, "input:");
    checkerr(trycomm(&home, &work, "ghost"), "missing:");

    run(
        &home,
        &[
            "template",
            "set",
            "--name",
            "sick",
            "--supply",
            "agy:gemini-4-carbon-low",
        ],
    );
    run(
        &home,
        &[
            "template",
            "health",
            "--name",
            "sick",
            "--vendor",
            "agy",
            "--healthy",
            "false",
        ],
    );
    checkerr(
        call(
            &home,
            &[
                "serve",
                "--formation",
                "f1",
                "--cwd",
                cwd,
                "--template",
                "sick",
            ],
        ),
        "policy:",
    );

    run(
        &home,
        &[
            "template",
            "health",
            "--name",
            "sick",
            "--vendor",
            "agy",
            "--healthy",
            "true",
        ],
    );
    let rawdir = dir
        .path()
        .join(OsString::from_vec(b"bad-\xff-dir".to_vec()));
    fs::create_dir_all(&rawdir).expect("rawdir");
    checkerr(trycomm(&home, &rawdir, "sick"), "utf-8");

    fs::write(home.join("logs"), "file").expect("log file");
    checkerr(trycomm(&home, &work, "sick"), "state:");

    let raw = fs::read_to_string(home.join("ledger.json")).expect("ledger");
    let parsed: Value = serde_json::from_str(&raw).expect("json");
    assert!(parsed["obligations"].as_object().expect("obs").is_empty());
    assert!(parsed["formations"].as_object().expect("forms").is_empty());
}
