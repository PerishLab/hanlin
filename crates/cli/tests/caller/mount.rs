use super::Env;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

pub(super) fn commission(env: &Env, formation: &str, tpl: &str, extra: &str) -> Command {
    let mut cmd = env.comm(formation, "author", tpl, extra);
    cmd.env_remove("CODEX_THREAD_ID")
        .env_remove("HANLIN_CODEX_NAMESPACE");
    cmd
}

pub(super) fn mountraw(home: &Path, input: &[u8], depth: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
    if depth {
        cmd.env("HANLIN_DEPTH", "1");
    } else {
        cmd.env_remove("HANLIN_DEPTH");
    }
    let mut child = cmd
        .args(["--home", home.to_str().expect("utf8"), "mount", "read"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn mount");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("write stdin");
    child.wait_with_output().expect("wait mount")
}

pub(super) fn mountok(home: &Path, body: &Value) -> Value {
    let raw = serde_json::to_vec(body).expect("json");
    let out = mountraw(home, &raw, false);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.len() <= 65_536);
    let val: Value = serde_json::from_slice(&out.stdout).expect("response json");
    assert!(val["rows"].as_array().expect("rows").len() <= 32);
    val
}

pub(super) fn mountdeny(home: &Path, raw: &[u8], needle: &str) {
    let out = mountraw(home, raw, false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "unexpected ok");
    assert!(out.stdout.is_empty(), "stdout leaked: {:?}", out.stdout);
    assert!(err.contains(needle), "stderr: {err}");
}

#[test]
fn mountreadonly() {
    let env = Env::new("", false);
    env.run(
        "template set --name dual --supply agy:gemini-4-argon-medium --supply codex:gpt-6.2-sol",
    );
    env.ok(&mut commission(
        &env,
        "alpha",
        "dual",
        "--caller none --verify --origin codex lab A",
    ));
    env.run("wait --formation alpha --settled --timeout 10");
    env.run("post --formation alpha --author coordinator --key p1 --body first-alpha");
    env.run("post --formation alpha --author coordinator --key p2 --body second-alpha");
    let inbox = env.run("inbox --formation alpha --reader reader --ack");
    assert_eq!(inbox["cursor"], 2);
    env.run("formation close --id alpha");

    env.ok(
        commission(&env, "beta", "dual", "--caller none --origin codex lab A")
            .env("HANLIN_MOCK_MODE", "initfail"),
    );
    env.run("wait --formation beta --settled --timeout 10");
    env.run("post --formation beta --author coordinator --key b1 --body \x1b[31mwarn\x1b[0m");

    env.ok(&mut commission(
        &env,
        "gamma",
        "dual",
        "--caller none --origin codex other A",
    ));
    env.run("wait --formation gamma --settled --timeout 10");
    env.ok(&mut commission(
        &env,
        "untagged",
        "dual",
        "--caller none --no-origin",
    ));
    env.run("wait --formation untagged --settled --timeout 10");

    let home = env.p("state");
    let ledger = home.join("ledger.json");
    let before = fs::read(&ledger).expect("ledger before");

    let origin = json!({"runtime": "codex", "namespace": "lab", "session": "A"});
    let withnull = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": "root", "cursor": null}),
    );
    let omitted = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": "root"}),
    );
    assert_eq!(withnull, omitted);
    assert_eq!(withnull["version"], 1);
    assert_eq!(withnull["title"], "Hanlin");
    assert!(
        withnull["summary"]
            .as_str()
            .expect("s")
            .contains("2 个编组")
    );
    let rows = withnull["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], "formation:beta");
    assert_eq!(rows[1]["id"], "formation:alpha");
    assert!(withnull["next"].is_null());

    let depthout = mountraw(
        &home,
        &serde_json::to_vec(&json!({"version": 1, "origin": origin, "page": "root"})).expect("j"),
        true,
    );
    assert!(depthout.status.success());

    let betapage = rows[0]["page"].as_str().expect("beta page");
    let beta = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": betapage, "cursor": null}),
    );
    let betarows = beta["rows"].as_array().expect("beta rows");
    assert!(
        betarows
            .iter()
            .any(|r| r["id"].as_str().expect("id").starts_with("unknown:"))
    );
    assert!(betarows.iter().any(|r| r["id"] == "seat:author"));
    assert!(
        betarows
            .iter()
            .any(|r| r["id"].as_str().expect("id").starts_with("obligation:"))
    );
    let bpost = betarows
        .iter()
        .find(|r| r["id"] == "post:1")
        .and_then(|r| r["page"].as_str())
        .expect("post 1");
    let bpostview = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": bpost, "cursor": null}),
    );
    assert!(
        bpostview["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .any(|r| r["text"].as_str().expect("t") == "warn")
    );

    let alphapage = rows[1]["page"].as_str().expect("alpha page");
    let alpha = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": alphapage, "cursor": null}),
    );
    let apost = alpha["rows"]
        .as_array()
        .expect("alpha rows")
        .iter()
        .find(|r| r["id"] == "post:2")
        .and_then(|r| r["page"].as_str())
        .expect("alpha post 2");
    let apostview = mountok(
        &home,
        &json!({"version": 1, "origin": origin, "page": apost, "cursor": null}),
    );
    assert_eq!(apostview["title"], "alpha #2");
    assert!(
        apostview["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .any(|r| r["text"] == "second-alpha")
    );

    let other = json!({"runtime": "codex", "namespace": "other", "session": "A"});
    let otherroot = mountok(
        &home,
        &json!({"version": 1, "origin": other, "page": "root", "cursor": null}),
    );
    assert_eq!(otherroot["rows"].as_array().expect("r").len(), 1);
    assert_eq!(otherroot["rows"][0]["id"], "formation:gamma");

    let empty = mountok(
        &home,
        &json!({
            "version": 1,
            "origin": {"runtime": "codex", "namespace": "lab", "session": "empty"},
            "page": "root",
            "cursor": null
        }),
    );
    assert_eq!(empty["summary"], "0 个编组");
    assert_eq!(empty["rows"], json!([]));

    let cross = serde_json::to_vec(&json!({
        "version": 1,
        "origin": other,
        "page": alphapage,
        "cursor": null
    }))
    .expect("cross");
    mountdeny(&home, &cross, "policy:");

    assert_eq!(fs::read(&ledger).expect("ledger after"), before);
}
