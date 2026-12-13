use super::{Env, STATUS, closed, setup, until};
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::process::{Child, Command};

const INBOX: &str = "inbox --formation watch --reader coordinator";
const EVIDENCE: &str = "formation review-evidence --id watch";

fn settled() -> (Env, u64) {
    let (env, ob) = setup("--observer-after 1");
    env.approve(ob, Some(env.bind()));
    env.duration(ob, 1_001, 0);
    (env, ob)
}

pub(super) fn accepted(env: &Env) -> (Child, Value) {
    let child = env.launch("report-hold");
    until(
        || {
            let status = env.run(STATUS);
            let receipt = &status["close_review"]["receipt"];
            receipt["received_at"].is_u64() && receipt["started_at"].is_u64()
        },
        6,
    );
    (child, env.run(STATUS)["close_review"].clone())
}

fn forwarded(env: &Env, close: &Value, outcome: &str) -> Value {
    let review = &close["observer"]["review"];
    assert_eq!(review["outcome"], outcome);
    assert_eq!(env.run(STATUS)["close_review"], *review);
    let inbox = env.run(INBOX);
    let posts = inbox["posts"].as_array().unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["sequence"], review["post"]);
    assert_eq!(posts[0]["close_review"]["id"], review["id"]);
    assert_eq!(posts[0]["close_review"]["outcome"], outcome);
    assert_eq!(posts[0]["mentions"], serde_json::json!(["coordinator"]));
    assert!(review["report"].is_null());
    posts[0]["body"].clone()
}

#[test]
fn validation() {
    let (env, _) = settled();
    let (child, accepted) = accepted(&env);
    let args: Vec<String> = serde_json::from_slice(&fs::read(env.p("late.json")).unwrap()).unwrap();
    let binding = accepted["binding"].as_u64().unwrap();
    let submit = |args: &[String]| Command::new(&args[0]).args(&args[1..]).output().unwrap();
    let mut wrong = args.clone();
    let index = args.iter().position(|arg| arg == "--binding").unwrap() + 1;
    wrong[index] = (binding + 1).to_string();
    assert!(!submit(&wrong).status.success());
    let mut conflict = args.clone();
    *conflict.last_mut().unwrap() = "different report".into();
    assert!(!submit(&conflict).status.success());
    assert!(submit(&args).status.success());
    env.ok(env
        .command(EVIDENCE)
        .env("HANLIN_OBSERVER", binding.to_string()));
    let status = env.run(STATUS);
    assert_eq!(status["close_review"], accepted);
    assert!(env.run(INBOX)["posts"].as_array().unwrap().is_empty());
    assert_eq!(status["status"], "open");
    fs::write(env.p("release"), "").unwrap();
    let close = closed(child);
    assert_eq!(
        forwarded(&env, &close, "completed_with_findings"),
        accepted["report"]
    );
    let receipt = &close["observer"]["review"]["receipt"];
    let end = receipt["turn_ended_at"].as_u64().unwrap();
    let received = receipt["received_at"].as_u64().unwrap();
    assert_eq!(receipt["report_wait_ms"], end - received);
    assert!(receipt["disposed_at"].as_u64().unwrap() >= end);
    assert!(!submit(&args).status.success());
}

#[test]
fn bytes() {
    let (env, _) = settled();
    let child = env.launch("hold-silent");
    until(|| env.requests() == 1, 6);
    let argv: Vec<String> =
        serde_json::from_slice(&fs::read(env.p("report-argv.json")).unwrap()).unwrap();
    let binding = env.run(STATUS)["close_review"]["binding"].to_string();
    let submit = |body: &str| {
        Command::new(&argv[0])
            .args(&argv[1..])
            .arg(body)
            .env("HANLIN_OBSERVER", &binding)
            .output()
            .unwrap()
    };
    let body = format!("{}a", "证".repeat(341));
    assert_eq!(body.len(), 1024);
    let rejected = submit(&format!("{body}a"));
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("1024"));
    assert!(env.run(STATUS)["close_review"]["receipt"]["received_at"].is_null());
    let accepted = submit(&body);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    fs::write(env.p("release"), "").unwrap();
    assert_eq!(
        forwarded(&env, &closed(child), "completed_with_findings"),
        body
    );
}

#[test]
fn interruptions() {
    for (mode, outcome) in [
        ("report-disconnect", "unknown"),
        ("report-failure", "failed"),
        ("report-hold", "unknown"),
    ] {
        let (env, ob) = settled();
        let close = if mode == "report-hold" {
            let (mut first, accepted) = accepted(&env);
            first.kill().unwrap();
            first.wait().unwrap();
            let close = closed(env.launch("findings"));
            fs::write(env.p("release"), "").unwrap();
            let review = &close["observer"]["review"];
            assert_eq!(review["id"], accepted["id"]);
            assert_eq!(review["deadline"], accepted["deadline"]);
            assert_eq!(
                review["receipt"]["received_at"],
                accepted["receipt"]["received_at"]
            );
            close
        } else {
            closed(env.launch(mode))
        };
        assert!(
            forwarded(&env, &close, outcome)
                .as_str()
                .unwrap()
                .contains(&format!("Obligation #{ob}"))
        );
        let event = &close["observer"]["review"]["receipt"];
        assert!(event["received_at"].is_u64());
        assert_eq!(event["turn_ended_at"].is_u64(), outcome == "failed");
        assert_eq!(closed(env.launch("findings")), close);
        assert_eq!(env.requests(), 1);
        assert_eq!(
            env.run(&format!("obligation read --obligation {ob}"))["state"],
            "approved"
        );
    }
}

#[test]
fn retry() {
    let (env, _) = settled();
    let (child, accepted) = accepted(&env);
    let binding = accepted["binding"].as_u64().unwrap();
    Store::mutate(&env.p("state"), |store| {
        store.stale("watch", "observer", binding)
    })
    .unwrap();
    fs::write(env.p("release"), "").unwrap();
    let failed = child.wait_with_output().unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("binding is not active"));
    let status = env.run(STATUS);
    assert_eq!(status["status"], "open");
    let review = &status["close_review"];
    assert_eq!(review["report"], accepted["report"]);
    assert_eq!(review["post"], Value::Null);
    assert!(review["receipt"]["disposed_at"].is_null());
    assert!(env.run(INBOX)["posts"].as_array().unwrap().is_empty());

    env.edit(|data| {
        let bindings = data["formations"]["watch"]["seats"]["observer"]["history"]
            .as_array_mut()
            .unwrap();
        let observer = bindings
            .iter_mut()
            .find(|entry| entry["id"] == binding)
            .unwrap();
        observer["lifecycle"] = "active".into();
    });
    let close = closed(env.launch("findings"));
    assert_eq!(
        close["observer"]["review"]["deadline"],
        accepted["deadline"]
    );
    assert_eq!(
        forwarded(&env, &close, "completed_with_findings"),
        accepted["report"]
    );
    assert_eq!(env.requests(), 1);
}

#[test]
fn history() {
    for mode in ["silent", "no-evidence"] {
        let (env, _) = settled();
        let bytes = || fs::read(env.p("state/ledger.json")).unwrap();
        let before = bytes();
        env.run(EVIDENCE);
        env.run(STATUS);
        assert_eq!(bytes(), before);
        let close = closed(env.launch(mode));
        let review = &close["observer"]["review"];
        assert_eq!(review["outcome"], "completed_without_findings");
        assert_eq!(review["receipt"]["evidence_at"].is_u64(), mode == "silent");
        assert!(review["receipt"]["received_at"].is_null());
        assert!(review["receipt"]["turn_ended_at"].is_u64());
        assert!(env.run(INBOX)["posts"].as_array().unwrap().is_empty());

        env.edit(|data| {
            data["formations"]["watch"]["observer"]["review"]
                .as_object_mut()
                .unwrap()
                .remove("receipt");
        });
        let legacy = bytes();
        assert!(env.run(STATUS)["close_review"]["receipt"].is_null());
        assert!(closed(env.launch("findings"))["observer"]["review"]["receipt"].is_null());
        env.run(EVIDENCE);
        assert_eq!(bytes(), legacy);
    }
}
