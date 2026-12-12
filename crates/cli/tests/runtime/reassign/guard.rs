use super::{AGY, CODEX, Desk, SERVE, STATUS, bind, deny, git};
use crate::{ledger, stderr};
use hanlin::store::Store;
use std::fs;

#[test]
fn freshness() {
    let desk = Desk::new("quiet");
    git(&desk.env, &["init", "--quiet"]);
    let file = desk.env.work.join("partial");
    fs::write(&file, "before").expect("partial");
    git(&desk.env, &["add", "partial"]);
    fs::write(&file, "change").expect("unstaged");
    let initial = desk.preview();
    fs::write(&file, "second").expect("same-size change");
    deny(&desk.env, &desk.apply(&initial), "preview is out of date");
    let changed = desk.preview();
    desk.observe("completed");
    deny(&desk.env, &desk.apply(&changed), "preview is out of date");
    let ready = desk.preview();
    desk.env
        .run("seat|revoke|--formation|handoff|--seat|author");
    bind(&desk.env, "author", AGY);
    deny(&desk.env, &desk.apply(&ready), "seat binding changed");
}

#[test]
fn state() {
    let desk = Desk::new("quiet");
    let plan = desk.preview();
    desk.env.run(&format!(
        "obligation|block|--obligation|{}|--binding|{}|--reason|await a decision",
        desk.task, desk.binding
    ));
    deny(&desk.env, &desk.apply(&plan), "obligation is not pending");
    let desk = Desk::new("quiet");
    let plan = desk.preview();
    desk.env.run(&format!(
        "obligation|submit|--obligation|{}|--binding|{}|--artifact|old-work",
        desk.task, desk.binding
    ));
    deny(&desk.env, &desk.apply(&plan), "obligation is not pending");
}

#[test]
fn ambiguity() {
    let desk = Desk::new("quiet");
    deny(
        &desk.env,
        &desk.request("--vendor|santi", "--preview"),
        "inspect template, lineage and quota",
    );
    let plan = desk.preview();
    desk.env.run(
        "obligation|assign|--formation|handoff|--seat|author|--duty|decide|--summary|also open",
    );
    deny(&desk.env, &desk.apply(&plan), "other open obligations");
    let desk = Desk::new("quiet");
    let plan = desk.preview();
    desk.observe("started");
    deny(
        &desk.env,
        &desk.apply(&plan),
        "prior delivery is unconfirmed",
    );
}

#[test]
fn authority() {
    let desk = Desk::new("quiet");
    let before = ledger(&desk.env.home);
    let preview = desk
        .env
        .cmd(&desk.request("--pin|codex:gpt-6.2-sol", "--preview"))
        .env("HANLIN_DEPTH", "1")
        .output()
        .expect("read-only preview");
    assert!(preview.status.success(), "{}", stderr(&preview));
    let plan: serde_json::Value = serde_json::from_slice(&preview.stdout).expect("plan");
    let token = plan["confirmation"].as_str().expect("confirmation");
    let command = desk.request(&format!("--pin|{CODEX}"), &format!("--confirm|{token}"));
    let attempt = desk
        .env
        .cmd(&command)
        .env("HANLIN_DEPTH", "1")
        .output()
        .expect("nested apply");
    assert!(!attempt.status.success());
    assert!(stderr(&attempt).contains("nested delegation forbidden"));
    assert_eq!(ledger(&desk.env.home), before);
    let receipt = desk.env.run(&command);
    assert_eq!(receipt["confirmation"], token);
    deny(
        &desk.env,
        &desk.request("--vendor|codex", &format!("--confirm|{token}")),
        "confirmation belongs to a different request",
    );
}

#[test]
fn unknown() {
    let desk = Desk::new("crash");
    let plan = desk.preview();
    desk.env.run(SERVE);
    let stopped = desk.env.run(STATUS);
    assert_eq!(stopped["unknowns"][0]["delivery"], "unknown");
    assert_eq!(stopped["unknowns"][0]["obligation"], desk.task);
    deny(
        &desk.env,
        &desk.apply(&plan),
        "prior delivery is unconfirmed",
    );
    deny(
        &desk.env,
        &desk.request("--vendor|codex", "--preview"),
        "reconcile the backend receipt and worktree",
    );
    let book = ledger(&desk.env.home);
    desk.env.run(SERVE);
    assert_eq!(ledger(&desk.env.home)["observations"], book["observations"]);
    assert_eq!(desk.env.run(STATUS)["waiting"][0]["id"], desk.task);
}

#[test]
fn released() {
    let mut desk = Desk::new("quiet");
    let binding = desk.binding.as_u64().expect("binding");
    let task = desk.task.as_u64().expect("task");
    Store::mutate(&desk.env.home, |s| {
        s.flight("handoff", "author", (binding, task))?;
        s.release("handoff", "author", binding)?;
        Ok(())
    })
    .expect("release during recorded flight");
    desk.binding = bind(&desk.env, "author", CODEX);
    deny(
        &desk.env,
        &desk.request("--vendor|codex", "--preview"),
        "prior delivery is unconfirmed",
    );
}

#[test]
fn receipt() {
    let desk = Desk::new("quiet");
    desk.observe("completed");
    let binding = desk.binding.as_u64().expect("binding");
    let task = desk.task.as_u64().expect("task");
    Store::mutate(&desk.env.home, |s| {
        s.flight("handoff", "author", (binding, task))?;
        s.stale("handoff", "author", binding)?;
        Ok(())
    })
    .expect("new flight after prior receipt");
    deny(
        &desk.env,
        &desk.request("--vendor|codex", "--preview"),
        "prior delivery is unconfirmed",
    );
    desk.observe("failed");
    assert_eq!(desk.preview()["last_delivery"], "failed");
}

#[test]
fn cooldown() {
    let desk = Desk::new("quota-first");
    fs::write(&desk.env.agy, crate::quota::AGY).expect("mock quota");
    desk.env.run(SERVE);
    let stopped = desk.env.run(STATUS);
    assert_eq!(stopped["unknowns"][0]["delivery"], "limited");
    deny(
        &desk.env,
        &desk.request(&format!("--pin|{AGY}"), "--preview"),
        "subscription supply unavailable",
    );
    let plan = desk.preview();
    assert_eq!(plan["observation"], stopped["unknowns"][0]["id"]);
    assert_eq!(plan["last_delivery"], "limited");
    let receipt = desk.env.run(&desk.apply(&plan));
    desk.env.run(SERVE);
    let view = desk.env.run(STATUS);
    assert_eq!(view["reviews"][0]["id"], desk.task);
    assert_eq!(view["reviews"][0]["author"], receipt["binding"]);
}
