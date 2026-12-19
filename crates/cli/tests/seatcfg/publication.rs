use super::Env;
use serde_json::json;
use std::fs;

#[test]
fn rename() {
    let env = Env::new("f-publish");
    let pending = env.path("rec/verify-1-1.json.t");
    fs::write(&pending, "").expect("create");
    assert!(!env.hascwd(&env.worka));

    let record = json!({"prompt": format!("- Target cwd: {}", env.worka.display())});
    fs::write(&pending, record.to_string()).expect("write");
    assert!(!env.hascwd(&env.worka));

    fs::rename(pending, env.path("rec/verify-1-1.json")).expect("publish");
    assert!(env.hascwd(&env.worka));
    assert!(!env.hascwd(&env.workb));
}

#[test]
#[should_panic(expected = "json: Error")]
fn corrupt() {
    let env = Env::new("f-corrupt");
    fs::write(env.path("rec/verify-1-1.json"), "{").expect("write");
    env.hascwd(&env.worka);
}
