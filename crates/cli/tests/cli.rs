use serde_json::Value;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn run(home: &Path, args: &[&str]) -> Value {
    let bin = env!("CARGO_BIN_EXE_hanlin");
    let out = Command::new(bin)
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .output()
        .expect("spawn hanlin");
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
