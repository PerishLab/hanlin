mod mention;
use super::{Env, until};
use serde_json::Value;
use std::fs;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(env: &Env, fail: bool) -> Service {
    let mut command = env.serve("held", "1");
    if fail {
        command.env("HANLIN_MOCK_FAIL_TEXT", "acknowledge");
    }
    Service(command.stdout(Stdio::null()).spawn().expect("serve"))
}

fn fresh() -> Env {
    let env = Env::new("conv-escalation", true);
    env.run(
        "formation create --id held --goal scope --seat author:author --seat beta:author --caller agy:conv-escalation",
    );
    let binding = env.run(
        "seat bind --tier standard --formation held --seat author --worker first --template solo",
    )["id"]
        .as_u64()
        .unwrap();
    let id =
        env.run(
            "obligation assign --formation held --seat author --duty implement --summary scope",
        )["id"]
            .as_u64()
            .unwrap();
    env.run(&format!(
        "obligation block --obligation {id} --binding {binding} --reason scope"
    ));
    env
}

fn setup() -> Env {
    let env = fresh();
    let path = env.p("state/ledger.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["transitions"][0]["at"] = Value::from(1);
    fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    env
}

fn status(env: &Env) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .arg("--home")
        .arg(env.p("state"))
        .args(["status", "--formation", "held"])
        .output()
        .expect("status");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

impl Env {
    fn another(&self) -> (u64, u64) {
        let binding = self.run(
        "seat bind --tier standard --formation held --seat beta --worker second --template solo",
    )["id"]
        .as_u64()
        .unwrap();
        let id = self
            .run("obligation assign --formation held --seat beta --duty implement --summary other")
            ["id"]
            .as_u64()
            .unwrap();
        self.run(&format!(
            "obligation block --obligation {id} --binding {binding} --reason another"
        ));
        (id, binding)
    }

    fn second(&self) -> Value {
        until(
            || status(self)["escalations"][1]["initial"] == "delivered",
            10,
        );
        let events = self.events();
        assert_eq!(events.len(), 1);
        let body = events[0]["body"].as_str().unwrap();
        assert!(body.contains("another"));
        assert!(!body.contains("seat `author`"));
        assert_eq!(body.matches("obligation acknowledge").count(), 1);
        events.into_iter().next().unwrap()
    }
}

#[test]
fn subsequent() {
    use hanlin::model::{Delivery, Observation};
    use hanlin::store::Store;
    let env = fresh();
    let first = launch(&env, false);
    until(
        || status(&env)["escalations"][0]["initial"] == "delivered",
        10,
    );
    drop(first);
    let state = status(&env);
    let binding = state["progress"][0]["current_binding"].as_u64().unwrap();
    let obligation = state["blocked"][0]["id"].as_u64();
    assert!(obligation.is_some());
    Store::mutate(&env.p("state"), |store| {
        store.observe(Observation {
            id: 0,
            formation: "held".to_owned(),
            seat: "author".to_owned(),
            binding,
            obligation,
            delivery: Delivery::Failed,
            detail: "late failure".to_owned(),
            usage: None,
            elapsed: None,
            at: None,
        })
    })
    .unwrap();
    let second = launch(&env, false);
    until(|| env.events().len() >= 2, 10);
    drop(second);
    let events = env.events();
    let body = events[1]["body"].as_str().unwrap();
    assert!(body.contains("late failure"));
    assert!(!body.contains("obligation acknowledge"));
    let _restart = launch(&env, false);
    until(|| status(&env)["runner_active"] == true, 5);
    thread::sleep(Duration::from_millis(450));
    assert_eq!(env.events().len(), 2);
}

#[test]
fn replacement() {
    let env = setup();
    hanlin::store::Store::mutate(&env.p("state"), |s| {
        let mut caller = s.inspect("held")?.caller.unwrap();
        caller.target = "replacement".to_owned();
        s.attach("held", Some(caller), true)?;
        Ok(())
    })
    .unwrap();
    env.another();
    let service = launch(&env, false);
    assert_eq!(env.second()["target"], "replacement");
    let first = &status(&env)["escalations"][0];
    assert_eq!(first["initial"], "changed");
    assert_eq!(first["reminder"]["callback"], "changed");
    assert_eq!(first["manual_followup"], true);
    drop(service);
}

#[test]
fn overlap() {
    let env = fresh();
    let service = launch(&env, true);
    until(
        || {
            status(&env)["caller"]["helddigest"]["reason"]
                .as_str()
                .is_some_and(|s| s.contains("caller boom"))
        },
        10,
    );
    drop(service);
    let (id, binding) = env.another();
    let next = launch(&env, false);
    assert_eq!(env.second()["target"], "conv-escalation");
    let view = status(&env);
    assert!(view["caller"]["error"].is_null());
    let first = &view["escalations"][0];
    assert_eq!(first["initial"], "unknown");
    assert_eq!(first["manual_followup"], true);
    assert!(first["summary"].as_str().unwrap().contains("未恢复"));
    drop(next);
    env.run(
        "post --formation held --author coordinator --mention beta --key answer --body continue",
    );
    env.run(&format!(
        "obligation submit --obligation {id} --binding {binding} --artifact done"
    ));
    let last = launch(&env, false);
    until(|| status(&env)["runner_active"] == true, 5);
    thread::sleep(Duration::from_millis(500));
    let attempts = fs::read_to_string(env.p("attempts.log")).unwrap();
    assert_eq!(attempts.lines().count(), 2);
    assert_eq!(status(&env)["escalations"][0]["initial"], "unknown");
    drop(last);
}

#[test]
fn restart() {
    for fail in [false, true] {
        let env = setup();
        let service = launch(&env, fail);
        until(
            || {
                let view = status(&env);
                if fail {
                    view["caller"]["helddigest"]["reason"]
                        .as_str()
                        .is_some_and(|s| s.contains("caller boom"))
                } else {
                    view["caller"]["digest"].is_string()
                }
            },
            10,
        );
        let view = status(&env);
        let event = &view["escalations"][0];
        let reminder = &event["reminder"];
        assert_eq!(event["manual_followup"], fail);
        assert_eq!(event["runner_active"], true);
        assert_eq!(event["initial"], reminder["callback"]);
        assert!(event["summary"].as_str().unwrap().contains("等待"));
        if fail {
            assert_eq!(reminder["callback"], "unknown");
            assert!(reminder["detail"].is_string());
        } else {
            assert_eq!(reminder["callback"], "delivered");
            let command = format!(
                "hanlin --home '{}' obligation acknowledge",
                env.p("state").display()
            );
            let events = env.events();
            assert_eq!(events.len(), 2);
            assert!(
                events
                    .iter()
                    .all(|e| e["body"].as_str().unwrap().contains(&command))
            );
        }
        drop(service);
        let mut second = launch(&env, false);
        until(|| status(&env)["runner_active"] == true, 5);
        thread::sleep(Duration::from_millis(1300));
        assert!(second.0.try_wait().unwrap().is_none());
        let attempts = fs::read_to_string(env.p("attempts.log")).unwrap();
        assert_eq!(attempts.lines().count(), 2);
        assert_eq!(status(&env)["sequence"], 1);
    }
}
