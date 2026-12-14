use super::{Env, ledger};
use std::fs;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

#[test]
#[rustfmt::skip]
fn idle() {
    let env = Env::new("quiet");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-quiet|--goal|g|--seat|author:author");
    env.run("obligation|assign|--formation|f-quiet|--seat|author|--duty|implement|--summary|w");
    env.linger("f-quiet");
    let book = ledger(&env.home);
    assert!(book["obligations"].as_object().expect("o").values().any(|o| o["state"] == "pending"));
    let view = env.run("status|--formation|f-quiet");
    assert_eq!(view["runner_active"], false);
    assert!(view["warning"].as_str().expect("hint").contains("hanlin serve --formation f-quiet"));
    let next = env.run("obligation|assign|--formation|f-quiet|--seat|author|--duty|implement|--summary|n");
    assert_eq!(next["runner_active"], false);
    assert!(next["warning"].as_str().expect("hint").contains("hanlin serve --formation f-quiet"));
}

#[test]
#[rustfmt::skip]
fn lease() {
    let env = Env::new("quiet");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-run|--goal|g|--seat|author:author");
    let mut child = env.cmd("serve|--formation|f-run|--cwd|CWD|--template|solo|--idle|30").stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("serve");
    let start = Instant::now();
    let live = loop {
        let view = env.run("status|--formation|f-run");
        if view["runner_active"] == true { break view; }
        assert!(start.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(50));
    };
    assert!(live["warning"].is_null());
    let job = env.run("obligation|assign|--formation|f-run|--seat|author|--duty|implement|--summary|w");
    assert_eq!(job["runner_active"], true);
    assert!(job["warning"].is_null());
    let _ = child.kill();
    let _ = child.wait();
    let dead = env.run("status|--formation|f-run");
    assert_eq!(dead["runner_active"], false);
    assert!(dead["warning"].as_str().expect("hint").contains("hanlin serve --formation f-run"));
}

#[test]
#[rustfmt::skip]
fn stale() {
    let env = Env::new("quiet");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-stale|--goal|g|--seat|author:author");
    env.run("obligation|assign|--formation|f-stale|--seat|author|--duty|implement|--summary|w");
    fs::write(env.home.join("serve-f-stale.lock"), []).expect("lock");
    let start = Instant::now();
    let view = env.run("status|--formation|f-stale");
    let next = env.run("obligation|assign|--formation|f-stale|--seat|author|--duty|implement|--summary|n");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(view["runner_active"], false);
    assert_eq!(next["runner_active"], false);
    assert!(view["warning"].as_str().expect("hint").contains("hanlin serve --formation f-stale"));
    assert!(next["warning"].as_str().expect("hint").contains("hanlin serve --formation f-stale"));
}

#[test]
fn reclaim() {
    let env = Env::new("solo");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|f-lock|--goal|g|--seat|author:author");
    env.linger("f-lock");
    let lock = env.home.join("serve-f-lock.lock");
    assert!(lock.exists());
    env.run("formation|close|--id|f-lock");
    assert!(!lock.exists());
}
