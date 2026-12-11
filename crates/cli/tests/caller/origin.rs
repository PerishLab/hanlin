use super::{Env, mount};
use serde_json::{Value, json};
use std::fs;
use std::process::Command;

fn commission(env: &Env, formation: &str, extra: &str) -> Command {
    let mut cmd = env.comm(formation, "author", "solo", extra);
    cmd.env_remove("CODEX_THREAD_ID")
        .env_remove("HANLIN_CODEX_NAMESPACE")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove("HANLIN_AGY_NAMESPACE");
    cmd
}

fn list(env: &Env, filter: &str) -> Vec<String> {
    let value = env.run(&format!("formation list {filter}"));
    value
        .as_array()
        .expect("list")
        .iter()
        .map(|item| item["id"].as_str().expect("formation id").to_owned())
        .collect()
}

fn wait(env: &Env, formation: &str, count: usize) -> Value {
    let view = env.run(&format!(
        "wait --formation {formation} --settled --timeout 10"
    ));
    assert_eq!(view["waiting"], json!([]));
    assert_eq!(view["unknowns"], json!([]));
    assert_eq!(view["reviews"].as_array().expect("reviews").len(), count);
    view
}

fn deny(cmd: &mut Command, needle: &str) {
    let out = cmd.output().expect("run");
    let detail = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && detail.contains(needle), "{detail}");
}

#[test]
fn lookup() {
    let env = Env::new("", true);
    let first = "--origin codex wss://server-a:8080 thread";
    let second = "--origin codex wss://server-b:8080 thread";
    let source =
        json!({"runtime": "codex", "namespace": "wss://server-a:8080", "session": "thread"});
    for (formation, filter) in [("alpha", first), ("beta", first), ("gamma", second)] {
        let receipt = env.ok(&mut commission(
            &env,
            formation,
            &format!("--caller none {filter}"),
        ));
        assert!(receipt["caller"].is_null());
        assert_eq!(receipt["waiting"].as_array().expect("pending").len(), 1);
    }
    assert_eq!(wait(&env, "alpha", 1)["origin"], source);
    env.ok(&mut commission(&env, "alpha", first));
    let view = wait(&env, "alpha", 2);
    assert_eq!(view["origin"], source);
    for formation in ["beta", "gamma"] {
        wait(&env, formation, 1);
    }
    for review in view["reviews"].as_array().expect("reviews") {
        let id = review["id"].as_u64().expect("obligation id");
        env.run(&format!(
            "obligation judge --obligation {id} --approved true --detail ok"
        ));
    }
    env.run("formation close --id alpha");
    env.run("post --formation beta --author coordinator --key p1 --body hello");
    let inbox = env.run("inbox --formation beta --reader reader --ack");
    assert_eq!(inbox["cursor"], 1);
    let ledger = env.p("state/ledger.json");
    let before = fs::read(&ledger).expect("ledger");
    assert_eq!(list(&env, first), ["alpha", "beta"]);
    assert_eq!(list(&env, second), ["gamma"]);
    assert!(list(&env, "--origin agy wss://server-a:8080 thread").is_empty());
    assert!(list(&env, "--origin codex wss://server-a:8080 other").is_empty());
    assert_eq!(list(&env, ""), ["alpha", "beta", "gamma"]);
    assert_eq!(fs::read(&ledger).expect("after query"), before);
    deny(
        &mut commission(&env, "beta", &format!("--caller agy:changed {second}")),
        "conflict: origin",
    );
    assert_eq!(fs::read(&ledger).expect("after conflict"), before);
}

#[test]
fn environment() {
    let env = Env::new("", true);
    let local = |formation, extra, namespace| {
        let mut cmd = commission(&env, formation, extra);
        cmd.env("CODEX_THREAD_ID", "thread")
            .env("HANLIN_CODEX_NAMESPACE", namespace);
        cmd
    };
    let receipt = env.ok(&mut local("local", "--caller agy:callback", "desk"));
    assert_eq!(receipt["caller"]["target"], "callback");
    assert_eq!(
        receipt["origin"],
        json!({"runtime": "codex", "namespace": "desk", "session": "thread"})
    );
    env.ok(&mut local("other", "--caller none", "studio"));
    env.ok(&mut local(
        "explicit",
        "--caller none --origin codex remote native",
        "desk",
    ));
    env.ok(&mut local("disabled", "--caller none --no-origin", "desk"));
    for formation in ["local", "other", "explicit", "disabled"] {
        wait(&env, formation, 1);
    }
    assert_eq!(list(&env, "--origin codex desk thread"), ["local"]);
    assert_eq!(list(&env, "--origin codex studio thread"), ["other"]);
    assert_eq!(list(&env, "--origin codex remote native"), ["explicit"]);
    assert!(
        env.run("status --formation disabled")
            .get("origin")
            .is_none()
    );
    deny(
        &mut local("local", "--caller none", "studio"),
        "conflict: origin",
    );
    assert_eq!(env.settled("local", 1)["caller"]["target"], "callback");
}

#[test]
fn agy() {
    let env = Env::new("", true);
    let mut cmd = commission(&env, "agy", "--caller none");
    cmd.env("ANTIGRAVITY_CONVERSATION_ID", "conv-agy-1");
    let view = env.ok(&mut cmd);
    assert_eq!(
        view["origin"],
        json!({"runtime":"agy","namespace":"antigravity","session":"conv-agy-1"})
    );
    let mut desk = commission(&env, "desk", "--caller none");
    desk.env("ANTIGRAVITY_CONVERSATION_ID", " conv-agy-2 ")
        .env("HANLIN_AGY_NAMESPACE", "win-desk");
    assert_eq!(
        env.ok(&mut desk)["origin"],
        json!({"runtime":"agy","namespace":"win-desk","session":"conv-agy-2"})
    );
    let mut disabled = commission(&env, "disabledagy", "--caller none --no-origin");
    disabled.env("ANTIGRAVITY_CONVERSATION_ID", "conv-agy-3");
    assert!(env.ok(&mut disabled)["origin"].is_null());
    let mut explicit = commission(
        &env,
        "explicitagy",
        "--caller none --origin codex desk native",
    );
    explicit.env("ANTIGRAVITY_CONVERSATION_ID", "conv-agy-4");
    assert_eq!(
        env.ok(&mut explicit)["origin"],
        json!({"runtime":"codex","namespace":"desk","session":"native"})
    );
}

#[test]
fn legacy() {
    let env = Env::new("", true);
    let mut initial = commission(&env, "legacy", "");
    initial.env("CODEX_THREAD_ID", "unknown-instance");
    let receipt = env.ok(&mut initial);
    assert!(receipt.get("origin").is_none());
    assert!(receipt["caller"].is_null());
    assert!(
        receipt["unavailable"]
            .as_str()
            .expect("unavailable")
            .contains("no addressable")
    );
    wait(&env, "legacy", 1);
    let mut later = commission(&env, "legacy", "");
    later
        .env("CODEX_THREAD_ID", "later-thread")
        .env("HANLIN_CODEX_NAMESPACE", "desk");
    assert!(env.ok(&mut later).get("origin").is_none());
    assert!(wait(&env, "legacy", 2).get("origin").is_none());
    deny(
        &mut commission(&env, "legacy", "--origin codex desk later-thread"),
        "conflict: origin",
    );
    assert_eq!(list(&env, ""), ["legacy"]);
    assert!(list(&env, "--origin codex desk later-thread").is_empty());
}

#[test]
fn extensions() {
    let env = Env::new("", true);
    let filter = "--origin codex desk thread";
    let receipt = env.ok(&mut commission(
        &env,
        "tagged",
        &format!("--no-serve --no-observer --caller none {filter}"),
    ));
    env.ok(&mut commission(
        &env,
        "legacy",
        "--no-serve --no-observer --caller none --no-origin",
    ));
    env.run("post --formation tagged --author coordinator --key first --body before");

    let path = env.p("state/ledger.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("json");
    let origin = raw["formations"]["tagged"]["origin"].clone();
    raw["formations"]["legacy"]["future_origin"] = origin.clone();
    let id = receipt["waiting"][0]["id"].as_u64().expect("obligation id");
    let obligation = format!("/obligations/{id}");
    let locations = [
        "",
        "/formations/tagged",
        "/formations/tagged/origin",
        "/formations/tagged/seats/author",
        "/posts/0",
        &obligation,
    ];
    for location in locations {
        raw.pointer_mut(location).expect(location)["extension"] = json!([location, {"flag": true}]);
    }
    fs::write(&path, serde_json::to_vec(&raw).expect("json")).expect("write ledger");
    let post = env.run("post --formation tagged --author coordinator --key next --body after");
    assert_eq!(post["sequence"], 2);

    let saved = fs::read(&path).expect("ledger");
    let result: Value = serde_json::from_slice(&saved).expect("json");
    for location in locations {
        assert_eq!(
            result.pointer(location).expect(location)["extension"],
            raw.pointer(location).expect(location)["extension"]
        );
    }
    assert!(result["formations"]["legacy"].get("origin").is_none());
    assert_eq!(result["formations"]["legacy"]["future_origin"], origin);
    assert_eq!(list(&env, filter), ["tagged"]);
    let page = mount::query(
        &env.p("state"),
        &json!({"version": 1, "origin": origin, "page": "root"}),
    );
    let rows = page["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "formation:tagged");
    assert_eq!(fs::read(&path).expect("after mount"), saved);
}

#[test]
fn versions() {
    let env = Env::new("", true);
    let path = env.p("state/ledger.json");
    let mut raw: Value = serde_json::from_slice(&fs::read(&path).expect("ledger")).expect("json");
    raw["version"] = json!(2);
    let saved = serde_json::to_vec_pretty(&raw).expect("json");
    fs::write(&path, &saved).expect("write future ledger");
    deny(
        &mut env.command("post --formation unknown --author coordinator --key p --body no"),
        "state: unsupported ledger version 2",
    );
    assert_eq!(fs::read(&path).expect("after post"), saved);
}

#[test]
fn rollback() {
    let env = Env::new("", true);
    let ledger = env.p("state/ledger.json");
    let before = fs::read(&ledger).expect("ledger");
    deny(
        &mut commission(
            &env,
            "refused",
            "--origin codex desk thread --verify --distinct",
        ),
        "policy:",
    );
    deny(
        env.command("formation list --origin codex desk").arg(" "),
        "input: origin",
    );
    deny(
        &mut env.command("formation list --origin codex desk"),
        "3 values required",
    );
    assert_eq!(fs::read(&ledger).expect("after refusal"), before);
    assert!(list(&env, "--origin codex desk thread").is_empty());
}
