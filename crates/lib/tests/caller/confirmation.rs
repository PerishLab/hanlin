use hanlin::board::{Submit, Task};
use hanlin::daemon::{Config, serve};
use hanlin::engine::Request;
use hanlin::model::{Activity, Candidate, Delivery, Duty, Policy, Tier, Vendor, Window};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tempfile::tempdir;

const CONTROLLED: &str = r#"import json, sys, time
from pathlib import Path

def send(frame):
    print(json.dumps(frame), flush=True)

def wait(name):
    end = time.monotonic() + 15
    while not Path(name).exists():
        if time.monotonic() >= end:
            raise TimeoutError(name)
        time.sleep(0.01)

case = Path("case").read_text()
for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg["method"]
    if method == "initialized":
        continue
    rid = msg["id"]
    results = {
        "initialize": {"protocolVersion": 1, "userAgent": "mock"},
        "thread/start": {"thread": {"id": "resident"}},
        "session/new": {"sessionId": "resident"},
        "session/set_model": {},
    }
    if method in results:
        send({"id": rid, "result": results[method]})
        continue
    assert method in ("turn/start", "session/prompt"), msg
    Path("received").touch()
    wait("progress")
    if case == "silent":
        break
    if case != "confirmed":
        send({"id": rid, "error": {"code": -32603, "message": case}})
        break
    if method == "turn/start":
        params = {"threadId": "resident", "turn": {"id": "t1", "status": "inProgress"}}
        send({"method": "turn/started", "params": {**params, "threadId": "other"}})
        send({"method": "turn/started", "params": params})
        wait("complete")
        send({"id": rid, "result": {"turn": params["turn"]}})
        params["turn"]["status"] = "completed"
        send({"method": "turn/completed", "params": params})
    else:
        update = {"sessionId": "resident", "update": {"sessionUpdate": "agent_message_chunk"}}
        send({"method": "session/update", "params": update})
        send({"method": "session/update", "params": update})
        wait("complete")
        send({"id": rid, "result": {"stopReason": "end_turn"}})
"#;

fn poll(home: &Path, ready: impl Fn(&Store) -> bool) -> Store {
    let start = Instant::now();
    loop {
        let store = Store::read(home).expect("read ledger");
        if ready(&store) {
            return store;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "ledger timeout");
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn run(vendor: Vendor, mock: &str, case: &str, terminal: Delivery) {
    let dir = tempdir().expect("tempdir");
    let cwd = dir.path().to_path_buf();
    let home = cwd.join("state");
    let script = cwd.join("worker.py");
    fs::write(&script, CONTROLLED).expect("script");
    fs::write(cwd.join("case"), case).expect("case");
    unsafe { std::env::set_var(mock, &script) };
    let (binding, obligation) = Store::mutate(&home, |s| {
        s.create("f", "test", vec![("author".into(), "author".into())])?;
        s.define(Spec {
            name: "test".into(),
            summary: "test".into(),
            tier: Some(Tier::Standard),
            supply: vec![Candidate {
                vendor,
                model: "test".into(),
                effort: None,
                healthy: true,
            }],
            charter: None,
            policy: Some(Policy::Autonomous),
        })?;
        let binding = s.bind(Request {
            formation: "f".into(),
            seat: "author".into(),
            worker: "worker".into(),
            role: None,
            template: "test".into(),
            tier: Some(Tier::Standard),
            pin: None,
            entry: "test".into(),
            confirmed: None,
            session: None,
            cwd: Some(cwd.clone()),
            distinct: false,
        })?;
        let ob = s.schedule(
            Task {
                formation: "f".into(),
                seat: "author".into(),
                duty: Duty::Implement,
                summary: "test".into(),
                post: None,
                artifact: None,
                against: None,
            },
            Some(Window::Short),
        )?;
        Ok((binding.id, ob.id))
    })
    .expect("setup");
    let cfg = Config {
        home: home.clone(),
        formation: "f".into(),
        cwd: cwd.clone(),
        template: "test".into(),
        tier: Tier::Standard,
        exe: std::env::current_exe().expect("exe"),
        idle: 1,
    };
    let daemon = thread::spawn(|| serve(cfg));
    let queued = poll(&home, |s| {
        cwd.join("received").exists()
            && s.ledger()
                .observations
                .iter()
                .any(|o| o.delivery == Delivery::Queued)
    });
    let view = queued.inspect("f").expect("inspect");
    let active = view.seats[0].active.as_ref().expect("binding");
    assert_eq!(active.activity, Activity::Waiting);
    assert!(active.outstanding.contains(&obligation));
    assert_eq!(queued.ledger().observations.len(), 1);
    assert_eq!(
        queued.ledger().obligations[&obligation]
            .timing
            .unwrap()
            .started,
        None
    );

    if terminal == Delivery::Completed {
        thread::sleep(Duration::from_millis(250));
    }
    fs::write(cwd.join("progress"), "").expect("progress");
    if terminal == Delivery::Completed {
        let started = poll(&home, |s| s.ledger().observations.len() >= 2);
        let view = started.inspect("f").expect("inspect");
        assert_eq!(
            view.seats[0].active.as_ref().expect("binding").activity,
            Activity::Running
        );
        let timing = started.ledger().obligations[&obligation].timing.unwrap();
        assert_eq!(
            timing
                .started
                .expect("started")
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis(),
            u128::from(started.ledger().observations[1].at.unwrap())
        );
        Store::mutate(&home, |s| {
            s.submit(Submit {
                obligation,
                binding,
                artifact: "result".into(),
                post: None,
            })?;
            Ok(())
        })
        .expect("submit");
        fs::write(cwd.join("complete"), "").expect("completion");
    }
    let done = poll(&home, |s| {
        s.ledger()
            .observations
            .iter()
            .any(|o| o.delivery == terminal)
    });
    assert!(daemon.join().expect("daemon thread").expect("serve"));
    unsafe { std::env::remove_var(mock) };

    let items = &done.ledger().observations;
    let expected = if terminal == Delivery::Completed {
        vec![Delivery::Queued, Delivery::Started, Delivery::Completed]
    } else {
        vec![Delivery::Queued, terminal]
    };
    assert_eq!(
        items.iter().map(|o| o.delivery).collect::<Vec<_>>(),
        expected
    );
    for item in items {
        assert_eq!((item.binding, item.obligation), (binding, Some(obligation)));
    }
    let view = done.inspect("f").expect("inspect");
    assert_ne!(
        view.seats[0].active.as_ref().expect("binding").activity,
        Activity::Running
    );
    if terminal == Delivery::Completed {
        let gap = items[2].at.unwrap() - items[1].at.unwrap();
        assert!(items[2].elapsed.unwrap().abs_diff(gap) < 100);
        assert!(items[1].at.unwrap() - items[0].at.unwrap() >= 250);
    } else {
        assert_eq!(
            done.ledger().obligations[&obligation]
                .timing
                .unwrap()
                .started,
            None
        );
        assert_eq!(items[1].elapsed, None);
    }
}
