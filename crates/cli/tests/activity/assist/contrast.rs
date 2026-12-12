use super::{Env, hold, pending, until, words};
use serde_json::Value;
use std::time::Instant;

fn investigator(env: &Env, form: &str, seat: &str, label: &str) -> u64 {
    env.run(
        &words(&[
            "seat",
            "bind",
            "--formation",
            form,
            "--seat",
            seat,
            "--worker",
            seat,
            "--template",
            "solo",
            "--tier",
            "light",
            "--entry",
            "resident",
            "--cwd",
            env.work.to_str().unwrap(),
        ]),
        None,
    );
    env.run(
        &words(&[
            "obligation",
            "assign",
            "--formation",
            form,
            "--seat",
            seat,
            "--duty",
            "decide",
            "--summary",
            &format!("inspect {label}"),
        ]),
        None,
    )["id"]
        .as_u64()
        .unwrap()
}

fn prepare(env: &Env, mode: &str) -> u64 {
    env.formation(mode, "heavy", "resident", &format!("combine {mode}"));
    let task = pending(&env.status(mode), "author");
    env.run(
        &words(&[
            "seat",
            "bind",
            "--formation",
            mode,
            "--seat",
            "verifier",
            "--worker",
            "review",
            "--role",
            "verifier",
            "--template",
            "solo",
            "--tier",
            "heavy",
            "--entry",
            "resident",
            "--cwd",
            env.work.to_str().unwrap(),
        ]),
        None,
    );
    if mode == "two" {
        env.enable(mode);
    }
    task
}

fn contrast(env: &Env, mode: &str, expected: u64) -> (u64, u64) {
    let start = Instant::now();
    let task = prepare(env, mode);
    let _serve = env.daemon(mode);
    let mut actions = Vec::new();
    if mode == "one" {
        until(|| env.obligation(task)["state"] == "blocked");
        let left = investigator(env, mode, "research-a", "a");
        actions.push("dispatch a");
        let right = investigator(env, mode, "research-b", "b");
        actions.push("dispatch b");
        until(|| {
            env.obligation(left)["state"] == "submitted"
                && env.obligation(right)["state"] == "submitted"
        });
        let left = env.obligation(left);
        let right = env.obligation(right);
        let relay = format!(
            "{}\n{}",
            left["artifact"].as_str().unwrap(),
            right["artifact"].as_str().unwrap()
        );
        env.run(
            &words(&[
                "post",
                "--formation",
                mode,
                "--author",
                "coordinator",
                "--key",
                "relay",
                "--body",
                &relay,
                "--mention",
                "author",
            ]),
            None,
        );
        actions.push("relay both results");
    }
    until(|| env.obligation(task)["state"] == "approved");
    let elapsed = start.elapsed();
    let seats = if mode == "one" {
        ["research-a", "research-b", "verifier"]
    } else {
        ["scout-a", "scout-b", "verifier"]
    };
    until(|| {
        seats
            .iter()
            .all(|seat| env.observations(mode, seat, "completed") == 1)
            && env.observations(mode, "author", "started")
                == env.observations(mode, "author", "completed")
    });
    let report = env.run(
        &words(&["usage", "--formation", mode, "--responsibility"]),
        None,
    );
    let completed = report["completed"].as_u64().unwrap();
    let delivery = &report["deliveries"];
    let ledger = env.book();
    let repairs = ledger["obligations"]
        .as_object()
        .unwrap()
        .values()
        .filter(|ob| ob["formation"] == mode && ob["duty"] == "repair")
        .count();
    assert_eq!(env.obligation(task)["artifact"], expected.to_string());
    assert!(env.events(&format!("{mode}.consumed")).contains("a="));
    assert_eq!(report["reported"].as_u64(), Some(completed));
    let tokens = &report["tokens"];
    assert_eq!(tokens["input"], 11 * completed);
    assert_eq!(tokens["cached"], 2 * completed);
    assert_eq!(tokens["cache_write"], completed);
    assert_eq!(tokens["output"], 5 * completed);
    assert_eq!(tokens["reasoning"], 3 * completed);
    assert_eq!(tokens["total"], 16 * completed);
    assert_eq!(delivery["settled"], 1);
    assert_eq!(delivery["approved"], 1);
    assert_eq!(report["responsibility"]["enrolled"], 1);
    assert_eq!(repairs, 0);
    assert_eq!(report["failed"], Value::from(0));
    assert_eq!(report["unknown"], Value::from(0));
    println!(
        "{mode}: root initial=1 final=0 intermediate={actions:?}, turns={completed}, elapsed_ms={}, repairs={repairs}, tokens={tokens}, deliveries={delivery}",
        elapsed.as_millis()
    );
    (actions.len() as u64, completed)
}

#[test]
fn comparison() {
    for (a, b, expected) in [(11, 13, 24), (23, 13, 36), (11, 19, 30)] {
        for mode in ["one", "two"] {
            let (env, _hold) = hold();
            env.plant("a", &format!("a={a}"));
            env.plant("b", &format!("b={b}"));
            let (root, turns) = contrast(&env, mode, expected);
            assert_eq!(
                std::fs::read_to_string(env.work.join("a")).unwrap(),
                format!("a={a}")
            );
            assert_eq!(
                std::fs::read_to_string(env.work.join("b")).unwrap(),
                format!("b={b}")
            );
            if mode == "two" {
                assert_eq!(root, 0);
                assert!((5..=6).contains(&turns), "{turns}");
            } else {
                assert_eq!((root, turns), (3, 5));
            }
        }
    }
}

#[test]
fn missing() {
    let (env, _hold) = hold();
    env.plant("a", "a=11");
    env.plant("b", "b=13");
    env.signal("hold-b");
    let task = prepare(&env, "two");
    let _serve = env.daemon("two");
    until(|| {
        !env.events("two.incomplete").is_empty()
            && env.observations("two", "author", "completed") == 2
    });
    assert_eq!(env.obligation(task)["state"], "pending");
    assert!(env.obligation(task)["artifact"].is_null());
    env.signal("b.release");
    until(|| env.obligation(task)["state"] == "approved");
    assert_eq!(env.obligation(task)["artifact"], "24");
}
