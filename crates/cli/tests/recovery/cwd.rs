use super::{Env, arr, ledger, s};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn recovery() {
    let env = Env::new();
    fs::write(env.2.join("fail.init"), "1").expect("fail");
    env.launch("f-rec", "rec");
    let first = env.wait("f-rec");
    assert_eq!(arr(&first, "unknowns").len(), 1);
    assert_eq!(first["unknowns"][0]["delivery"], "failed");

    env.run("seat|revoke|--formation|f-rec|--seat|author");
    fs::remove_file(env.2.join("fail.init")).expect("heal");
    let line = "serve|--formation|f-rec|--cwd|CWD|--template|rec|--idle|1";
    let mut daemon = env.spawn(line, None);
    let start = Instant::now();
    let done = env.wait("f-rec");
    assert!(daemon.wait().expect("w").success() && start.elapsed() >= Duration::from_millis(200));
    assert!(arr(&done, "unknowns").is_empty() && arr(&done, "waiting").is_empty());
    assert_eq!(done["reviews"][0]["state"], "submitted");
    assert_eq!(done["seats"][0]["active"]["activity"], "idle");
    let raw = ledger(&env.1);
    let obs = arr(&raw, "observations");
    let has = |d: &str| obs.iter().any(|o| o["delivery"] == d);
    assert!(has("failed") && has("completed"));
}

fn submitted(env: &Env) {
    env.run("template|set|--name|rec|--supply|agy:gemini-4-argon-medium");
    let view = env.run("commission|--formation|f-cwd|--goal|ship|--seat|member|--tier|standard|--cwd|CWD|--template|rec|--summary|work|--verify|--no-serve|--caller|none");
    let obligation = &view["waiting"][0]["id"];
    let author = env.run("seat|bind|--formation|f-cwd|--seat|member|--worker|author|--tier|standard|--template|rec|--cwd|CWD");
    let binding = &author["id"];
    env.run(&format!(
        "obligation|submit|--obligation|{obligation}|--binding|{binding}|--artifact|artifact:ok"
    ));
    fs::remove_dir(&env.2).expect("release member directory");
}

fn serve(env: &Env) -> Value {
    assert_eq!(
        env.run(&format!(
            "serve|--formation|f-cwd|--cwd|{}|--template|rec|--idle|1",
            s(env.0.path())
        )),
        true
    );
    env.wait("f-cwd")
}

fn verifier(view: &Value) -> &Value {
    &arr(view, "seats")
        .iter()
        .find(|seat| seat["seat"] == "verifier-member")
        .expect("paired verifier")["active"]
}

#[test]
fn missing() {
    let env = Env::new();
    let canonical = fs::canonicalize(&env.2).expect("member directory");
    submitted(&env);
    let first = serve(&env);
    let failures = arr(&first, "unknowns");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["seat"], "verifier-member");
    assert_eq!(failures[0]["delivery"], "failed");
    assert_eq!(verifier(&first)["lifecycle"], "stale");
    let path = s(&canonical).trim_start_matches(r"\\?\");
    assert_eq!(verifier(&first)["snapshot"]["cwd"], path);
    let detail = failures[0]["detail"].as_str().expect("failure detail");
    assert!(
        detail.contains(&format!("working directory missing: {path}")),
        "{detail}"
    );
    assert!(!detail.contains("spawn agy"), "{detail}");
}

#[test]
fn resume() {
    let env = Env::new();
    submitted(&env);
    let first = serve(&env);
    let review = &first["waiting"][0]["id"];
    assert_eq!(verifier(&first)["lifecycle"], "stale");
    env.run("seat|revoke|--formation|f-cwd|--seat|verifier-member");
    let bind = "seat|bind|--formation|f-cwd|--seat|verifier-member|--worker|recovery|--tier|standard|--template|rec|--cwd";
    env.deny(&format!("{bind}|CWD"), "cwd does not exist");
    let integration = env.0.path().join("integration");
    fs::create_dir(&integration).expect("integration");
    let binding = env.run(&format!("{bind}|{}", integration.join(".").display()));
    let canonical = fs::canonicalize(&integration).expect("integration directory");
    assert_eq!(
        binding["snapshot"]["cwd"],
        s(&canonical).trim_start_matches(r"\\?\")
    );
    let done = serve(&env);
    assert_eq!(verifier(&done)["id"], binding["id"]);
    assert!(arr(&done, "waiting").is_empty() && arr(&done, "unknowns").is_empty());
    let approved = arr(&done, "reviews")
        .iter()
        .find(|obligation| obligation["id"] == *review)
        .expect("same review");
    assert_eq!(approved["state"], "approved");
    let actual = fs::read_to_string(integration.join("verified.seen")).expect("worker cwd");
    assert_eq!(
        fs::canonicalize(Path::new(&actual)).expect("actual cwd"),
        canonical
    );
}
