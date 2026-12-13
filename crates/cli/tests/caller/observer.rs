mod contrast;
mod evidence;
mod fixture;
mod report;
mod supply;

use super::{Env, until};
use fixture::{closed, setup};
use hanlin::store::Store;
use std::fs;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CLOSE: &str = "formation close --id watch";
const STATUS: &str = "status --formation watch";
#[test]
fn thresholds() {
    struct Case {
        options: &'static str,
        elapsed: u64,
        delay: u64,
        outcome: &'static str,
        requests: usize,
    }

    for Case {
        options,
        elapsed,
        delay,
        outcome,
        requests,
    } in [
        Case {
            options: "",
            elapsed: 599_999,
            delay: 2_000_000,
            outcome: "skipped",
            requests: 0,
        },
        Case {
            options: "",
            elapsed: 600_000,
            delay: 0,
            outcome: "skipped",
            requests: 0,
        },
        Case {
            options: "",
            elapsed: 600_001,
            delay: 0,
            outcome: "completed_without_findings",
            requests: 1,
        },
        Case {
            options: "--no-observer",
            elapsed: 900_000,
            delay: 0,
            outcome: "disabled",
            requests: 0,
        },
        Case {
            options: "--observer-after 1",
            elapsed: 1_001,
            delay: 0,
            outcome: "completed_without_findings",
            requests: 1,
        },
    ] {
        let (env, ob) = setup(options);
        env.approve(ob, Some(env.bind()));
        env.duration(ob, elapsed, delay);
        let close = closed(env.launch("silent"));
        assert_eq!(close["observer"]["review"]["outcome"], outcome);
        assert_eq!(close["observer"]["review"]["business_elapsed_ms"], elapsed);
        assert_eq!(env.run(STATUS)["close_review"], close["observer"]["review"]);
        assert_eq!(
            env.run("inbox --formation watch --reader coordinator")["posts"],
            serde_json::json!([])
        );
        assert_eq!(env.requests(), requests);
        assert_eq!(closed(env.launch("findings")), close);
        assert_eq!(env.requests(), requests);
    }
}

#[test]
fn attention() {
    let (env, ob) = setup("");
    let binding = env.bind();
    let id = ob.to_string();
    env.edit(|data| {
        let created = data["obligations"][&id]["created"].as_u64().unwrap();
        data["obligations"][&id]["created"] = (created - 601_000).into();
    });
    env.run(&format!("observe --formation watch --seat author --binding {binding} --obligation {ob} --delivery failed --detail handshake"));
    let waiter = env.run("wait --formation watch --settled --timeout 1");
    assert_eq!(waiter["unknowns"][0]["delivery"], "failed");
    env.run(&format!(
        "obligation block --obligation {ob} --binding {binding} --reason waiting"
    ));
    let mut daemon = env
        .mock(
            "serve --formation watch --cwd CWD --template solo --idle 1",
            "silent",
        )
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    let refused = env.mock(CLOSE, "silent").output().unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("unresolved obligations"));
    assert!(!env.p("boots").exists());
    assert!(env.run(STATUS)["close_review"].is_null());
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    env.run(
        "post --formation watch --author coordinator --mention author --key resume --body proceed",
    );
    env.approve(ob, Some(binding));
    assert!(env.run("wait --formation watch --settled --timeout 1")["close_review"].is_null());
    assert_eq!(
        closed(env.launch("silent"))["observer"]["review"]["outcome"],
        "completed_without_findings"
    );
}

#[test]
fn concurrency() {
    let (env, ob) = setup("");
    env.approve(ob, Some(env.bind()));
    env.duration(ob, 600_001, 0);
    let first = env.launch("hold");
    until(|| env.requests() == 1, 6);
    let second = env.launch("hold");
    assert_eq!(env.run(STATUS)["close_review"]["outcome"], "sending");
    fs::write(env.p("release"), "").unwrap();
    let receipt = closed(first);
    assert_eq!(closed(second), receipt);
    assert_eq!(env.requests(), 1);
    let review = &receipt["observer"]["review"];
    assert_eq!(review["outcome"], "completed_with_findings");
    let post = env.run(&format!(
        "read --formation watch --sequence {}",
        review["post"]
    ));
    assert_eq!(post["mentions"], serde_json::json!(["coordinator"]));
    assert!(
        post["body"]
            .as_str()
            .unwrap()
            .contains(&format!("Obligation #{ob}"))
    );
    let args: Vec<String> = serde_json::from_slice(&fs::read(env.p("late.json")).unwrap()).unwrap();
    assert!(
        !Command::new(&args[0])
            .args(&args[1..])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn appended() {
    let (env, ob) = setup("");
    let binding = env.bind();
    env.approve(ob, Some(binding));
    env.duration(ob, 600_001, 0);
    let (first, accepted) = report::accepted(&env);
    let next = env
        .run("obligation assign --formation watch --seat author --duty implement --summary added")
        ["id"]
        .as_u64()
        .unwrap();
    fs::write(env.p("release"), "").unwrap();
    let out = first.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unresolved obligations"));
    assert_eq!(env.run(STATUS)["waiting"][0]["id"], next);
    env.approve(next, Some(binding));
    let receipt = closed(env.launch("findings"));
    assert_eq!(receipt["status"], "closed");
    let review = &receipt["observer"]["review"];
    assert_eq!(review["scope_changed"], true);
    assert_eq!(review["report"], accepted["report"]);
    assert_eq!(
        review["receipt"]["received_at"],
        accepted["receipt"]["received_at"]
    );
    assert_eq!(review["deadline"], accepted["deadline"]);
    assert!(review["post"].is_null());
    assert_eq!(env.requests(), 1);
    assert!(
        env.run("inbox --formation watch --reader coordinator")["posts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn cold() {
    let (env, ob) = setup("");
    env.approve(ob, Some(env.bind()));
    env.duration(ob, 600_001, 0);
    let start = Instant::now();
    let receipt = closed(env.launch("cold"));
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_secs(29) && elapsed < Duration::from_secs(32),
        "{elapsed:?}"
    );
    assert_eq!(receipt["observer"]["review"]["outcome"], "timed_out");
    assert_eq!(env.requests(), 0);
}

#[test]
fn timeout() {
    let (reported, first, released) = hanging("report-hold");
    let (silent, second, _) = hanging("hold");
    let received = &reported.run(STATUS)["close_review"];
    assert!(received["receipt"]["received_at"].is_u64());
    assert!(received["report"].is_string());
    let mut duplicate = Some(reported.launch("report-hold"));
    let cases = [
        (silent, second, None),
        (reported, first, Some(received.clone())),
    ];
    for (env, process, accepted) in cases {
        let close = closed(process);
        let review = &close["observer"]["review"];
        assert_eq!(review["outcome"], "timed_out");
        assert_eq!(env.run(STATUS)["close_review"], *review);
        assert!(review["receipt"]["evidence_at"].is_u64());
        assert!(review["receipt"]["started_at"].is_u64());
        let deadline = review["deadline"].as_u64().unwrap();
        let disposed = review["receipt"]["disposed_at"].as_u64().unwrap();
        eprintln!("deadline={deadline} disposed_at={disposed}");
        assert!(
            disposed >= deadline,
            "disposed at {disposed} before {deadline}"
        );
        assert!(review["receipt"]["turn_ended_at"].is_null());
        assert_eq!(env.requests(), 1);
        let inbox = env.run("inbox --formation watch --reader coordinator");
        let posts = inbox["posts"].as_array().unwrap();
        if let Some(accepted) = accepted {
            assert_eq!(closed(duplicate.take().unwrap()), close);
            assert_eq!(review["deadline"], accepted["deadline"]);
            let released = released.duration_since(UNIX_EPOCH).unwrap().as_millis();
            assert!(
                u128::from(deadline) + 500 <= released + 30_000,
                "deadline {deadline} must include the entry lock wait ending at {released}"
            );
            assert_eq!(
                review["receipt"]["received_at"],
                accepted["receipt"]["received_at"]
            );
            assert_eq!(
                posts.len(),
                1,
                "the accepted report must be forwarded at timeout"
            );
            assert_eq!(posts[0]["body"], accepted["report"]);
            assert_eq!(posts[0]["close_review"]["outcome"], "timed_out");
            assert_eq!(posts[0]["sequence"], review["post"]);
            assert_eq!(
                review["receipt"]["report_wait_ms"],
                review["deadline"].as_u64().unwrap()
                    - accepted["receipt"]["received_at"].as_u64().unwrap()
            );
            assert!(review["report"].is_null());
        } else {
            assert!(review["receipt"]["received_at"].is_null());
            assert!(review["post"].is_null());
            assert!(posts.is_empty());
        }
    }
}

fn hanging(mode: &str) -> (Env, std::process::Child, SystemTime) {
    let (env, ob) = setup("");
    env.approve(ob, Some(env.bind()));
    env.duration(ob, 600_001, 0);
    let (first, released) = Store::mutate(&env.p("state"), |_| {
        let first = env.launch(mode);
        if mode == "report-hold" {
            thread::sleep(Duration::from_millis(1500));
        }
        Ok((first, SystemTime::now()))
    })
    .unwrap();
    until(|| env.requests() == 1, 6);
    if mode == "report-hold" {
        until(|| env.run(STATUS)["close_review"]["report"].is_string(), 6);
    }
    (env, first, released)
}
