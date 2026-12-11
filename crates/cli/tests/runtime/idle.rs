use super::{Env, ledger};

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
