use super::{AGY, CODEX, Desk, GROK, SERVE, STATUS, bind, deny};
use crate::{CODEX as SCRIPT, Env, ledger, stderr};
use serde_json::json;
use std::fs;

#[test]
fn independent() {
    let env = Env::new("quiet");
    env.template("pool", &[AGY, CODEX, GROK]);
    let initial = env.run("commission|--formation|handoff|--goal|ship|--cwd|CWD|--template|pool|--tier|standard|--verify|--distinct|--summary|work|--caller|none|--no-origin|--no-serve");
    let original = &initial["waiting"][0]["id"];
    let author = bind(&env, "author", AGY);
    let artifact = "to-review";
    env.run(&format!(
        "obligation|submit|--obligation|{original}|--binding|{author}|--artifact|{artifact}"
    ));
    let binding = bind(&env, "verifier", GROK);
    let mut check = env.run(&format!("obligation|assign|--formation|handoff|--seat|verifier|--duty|verify|--summary|review|--artifact|{artifact}|--against|{original}"));
    let desk = Desk {
        env,
        task: check["id"].clone(),
        binding,
    };
    deny(
        &desk.env,
        &desk.request(&format!("--pin|{AGY}"), "--preview"),
        "inspect template, lineage and quota",
    );
    let preview = desk.preview();
    assert_eq!(preview["distinct"], true);
    assert_eq!(preview["role"], "verifier");
    assert_eq!(preview["duty"], "verify");
    assert_eq!(preview["tier"], "standard");
    let receipt = desk.env.run(&desk.apply(&preview));
    let before = ledger(&desk.env.home);
    if let Some(map) = check.as_object_mut() {
        map.remove("runner_active");
        map.remove("warning");
    }
    assert_eq!(before["obligations"][desk.task.to_string()], check);
    let script = SCRIPT.replace(
        "if jm:",
        "if jm:\n            assert 'without modifying tracked source files' in text\n            assert 'to-review' in text",
    );
    fs::write(&desk.env.codex, script).expect("mock review");
    let served = desk
        .env
        .cmd(SERVE)
        .env(
            "HANLIN_MOCK_GROK",
            desk.env.dir.path().join("unexpected-grok"),
        )
        .output()
        .expect("serve with isolated adaptors");
    assert!(served.status.success(), "{}", stderr(&served));
    let view = desk.env.run(STATUS);
    assert_eq!(view["reassignments"][0]["binding"], receipt["binding"]);
    let reviews = view["reviews"].as_array().expect("reviews");
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews[0]["author"], author);
    assert_eq!(reviews[0]["artifact"], artifact);
    assert_eq!(reviews[0]["state"], "approved");
    assert_eq!(reviews[1]["id"], desk.task);
    assert_eq!(reviews[1]["against"], original.clone());
    assert_eq!(reviews[1]["artifact"], json!(artifact));
    assert_eq!(reviews[1]["state"], "approved");
}
