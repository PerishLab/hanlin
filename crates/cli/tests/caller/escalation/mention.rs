use super::{Env, Service, fresh, launch, setup, status, until};
use hanlin::store::Store;
use serde_json::{Value, json};
use std::fs;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

fn verifier(env: &Env) -> String {
    Store::mutate(&env.p("state"), |s| {
        s.ensure("held", "verifier", "verifier")
    })
    .unwrap();
    let id = &env.run("seat bind --tier standard --formation held --seat verifier --worker review --template solo")["id"];
    format!("post --formation held --author verifier --binding {id}")
}

fn acknowledge(env: &Env) -> Value {
    let event = &status(env)["escalations"][0];
    env.run(&format!(
        "obligation acknowledge --obligation {} --block {}",
        event["obligation"], event["block"]
    ))
}

fn deny(env: &Env, cmd: &str, body: &str, needle: &str) {
    let ledger = env.p("state/ledger.json");
    let before = fs::read(&ledger).unwrap();
    let out = env.command(cmd).args(["--body", body]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains(needle), "{error}");
    assert_eq!(fs::read(ledger).unwrap(), before);
}

#[test]
fn address() {
    let env = fresh();
    let prefix = verifier(&env);
    let cmd = format!("{prefix} --key note");
    for body in [
        "@coordinator",
        " \n@coordinator 请恢复",
        "@coordinator：恢复",
        "@coordinator, resume",
        "@coordinator（续）请恢复",
        "@coordinator【紧急】请恢复",
        "@coordinator「请恢复」",
        "@coordinator(again)",
        "@coordinator[urgent]",
    ] {
        deny(&env, &cmd, body, "--mention coordinator");
    }
    deny(
        &env,
        &format!("{cmd} --reply --mention author"),
        "@coordinator: scope",
        "--mention coordinator",
    );
    env.run(&format!("{cmd} --body evidence"));
    for suffix in ["", "--reply --mention author"] {
        deny(
            &env,
            &format!("{cmd} {suffix} --mention coordinator"),
            "evidence",
            "key",
        );
    }
    for (index, body) in [
        "见 @coordinator",
        "> @coordinator",
        "`@coordinator`",
        "\"@coordinator\"",
        "@coordinator-dev",
        "@coordinator.example",
        "@coordinators",
    ]
    .iter()
    .enumerate()
    {
        env.ok(env
            .command(&format!("{prefix} --key k{index}"))
            .args(["--body", body]));
    }
    let view = status(&env);
    assert_eq!(view["sequence"], 8);
    assert!(
        view["posts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["callback"].is_null() && p["manual_followup"] == false)
    );
    assert_eq!(view["blocked"].as_array().unwrap().len(), 1);
    deny(
        &env,
        "post --formation held --author verifier --binding 9999 --key stale --mention coordinator",
        "restore",
        "binding",
    );
}

#[test]
fn recovery() {
    let env = setup();
    let prefix = verifier(&env);
    let service = launch(&env, false);
    until(
        || status(&env)["escalations"][0]["initial"] == "delivered",
        10,
    );
    drop(service);
    let receipt = acknowledge(&env);
    env.run(&format!("{prefix} --key note --body evidence"));
    let cmd = format!("{prefix} --key restore --mention coordinator --body @coordinator:restore");
    let post = env.run(&cmd);
    assert_eq!(env.run(&cmd), post);
    let pending = status(&env);
    assert_eq!(pending["posts"][1]["callback"], "pending");
    assert_eq!(pending["posts"][1]["manual_followup"], true);
    let second = launch(&env, false);
    until(|| status(&env)["posts"][1]["callback"] == "delivered", 10);
    drop(second);
    let third = launch(&env, false);
    until(|| status(&env)["runner_active"] == true, 5);
    thread::sleep(Duration::from_millis(1100));
    let view = status(&env);
    let event = &view["escalations"][0];
    assert_eq!(event["waiting_seconds"], receipt["waiting_seconds"]);
    assert!(event["acknowledged_seconds"].as_u64().unwrap() > 0);
    assert_eq!(event["subsequent_requests"], json!([3]));
    assert_eq!(event["current"], true);
    assert!(event["resumed_at"].is_null());
    assert_eq!(event["reminder"]["post"], 1);
    assert_eq!(view["posts"][1]["manual_followup"], false);
    let events = env.events();
    assert_eq!(events.len(), 3);
    assert_eq!(events[2]["target"], "conv-escalation");
    assert!(
        events[2]["body"]
            .as_str()
            .unwrap()
            .contains("@coordinator:restore")
    );
    drop(third);
}

#[test]
fn failure() {
    let env = fresh();
    let prefix = verifier(&env);
    acknowledge(&env);
    let cmd = format!("{prefix} --mention coordinator --key first --body restore");
    env.run(&cmd);
    let mut command = env.serve("held", "1");
    let service = Service(
        command
            .env("HANLIN_MOCK_FAIL_TEXT", "restore")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    until(|| status(&env)["posts"][0]["failed"] == true, 10);
    drop(service);
    env.run(&cmd);
    env.run(&format!(
        "{prefix} --mention coordinator --key second --body retry"
    ));
    let second = launch(&env, false);
    until(|| status(&env)["posts"][1]["callback"] == "delivered", 10);
    let view = status(&env);
    assert_eq!(view["posts"][0]["callback"], "unknown");
    assert_eq!(view["posts"][0]["manual_followup"], true);
    assert_eq!(view["escalations"][0]["subsequent_requests"], json!([1, 2]));
    assert!(view["caller"]["error"].is_null());
    assert_eq!(
        fs::read_to_string(env.p("attempts.log"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    drop(second);
}

#[test]
fn history() {
    let env = fresh();
    let prefix = verifier(&env);
    acknowledge(&env);
    let cmd = format!("{prefix} --mention coordinator");
    env.run(&format!("{cmd} --key legacy --body legacy"));
    let path = env.p("state/ledger.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data.as_object_mut().unwrap().remove("requests");
    fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    env.run(&format!("{cmd} --key previous --body previous"));
    Store::mutate(&env.p("state"), |s| {
        let mut caller = s.inspect("held")?.caller.unwrap();
        caller.instance = Some("different".into());
        s.attach("held", Some(caller), true)?;
        Ok(())
    })
    .unwrap();
    env.run(&format!("{cmd} --key current --body current"));
    let service = launch(&env, false);
    until(|| status(&env)["posts"][2]["callback"] == "delivered", 10);
    let view = status(&env);
    assert_eq!(view["posts"][0]["callback"], "unknown");
    assert_eq!(view["posts"][1]["callback"], "changed");
    assert_eq!(env.events().len(), 1);
    assert!(
        env.events()[0]["body"]
            .as_str()
            .unwrap()
            .ends_with("current")
    );
    drop(service);
}
