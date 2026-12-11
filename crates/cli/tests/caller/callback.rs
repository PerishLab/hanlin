use super::protocol::Fixture;
use serde_json::Value;
use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};

const WORKER: &str = r#"import json, os, re, subprocess, sys
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"):
        send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-1"}, "model": "gpt-6.2-sol"}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"
        send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        found = re.search(r"`([^`]+obligation submit[^`]+)`", m["params"]["input"][0]["text"])
        if found and os.environ.get("HANLIN_TEST_MENTION") == "1":
            post = re.search(r"`([^`]+post --formation [^`]+)`", m["params"]["input"][0]["text"])
            subprocess.run(post.group(1).replace("<summary>", "question") + " --mention coordinator", shell=True, check=True)
        if found:
            subprocess.run(found.group(1).replace("<concise-result-or-path>", "artifact:v1"), shell=True, check=True)
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-1", "turn": {"id": tid, "status": "completed"}}})
"#;

struct Env {
    dir: TempDir,
    hub: Fixture,
    mention: bool,
}

impl Env {
    fn new(mode: &'static str) -> Self {
        let dir = tempdir().expect("dir");
        std::fs::write(dir.path().join("codex.py"), WORKER).unwrap();
        std::fs::create_dir_all(dir.path().join("work")).expect("work");
        let hub = Fixture::new();
        hub.set(mode);
        Self {
            dir,
            hub,
            mention: mode == "mixed",
        }
    }

    fn cmd(&self, line: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        let line = line.replace("CWD", self.dir.path().join("work").to_str().expect("utf8"));
        cmd.env_remove("HANLIN_DEPTH")
            .env("HANLIN_TEST_MENTION", if self.mention { "1" } else { "0" })
            .env_remove("HANLIN_CALLER")
            .env_remove("HANLIN_MOCK_CALLER")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env("CODEX_HOME", self.dir.path())
            .env("HANLIN_MOCK_CODEX", self.dir.path().join("codex.py"))
            .env(
                "HANLIN_CODEX_ENDPOINT",
                format!("ws://{}", self.hub.address),
            )
            .env("CODEX_THREAD_ID", "thread-a")
            .args([
                "--home",
                self.dir.path().join("state").to_str().expect("utf8"),
                "--json",
            ])
            .args(line.split_whitespace());
        cmd
    }

    fn ok(&self, line: &str) -> Value {
        let out = self.cmd(line).output().expect("run");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(15), "timeout");
        thread::sleep(Duration::from_millis(30));
    }
}

fn count(log: &[String], prefix: &str) -> usize {
    log.iter().filter(|line| line.starts_with(prefix)).count()
}

#[test]
fn automatic() {
    let env = Env::new("idle");
    env.ok("template set --name solo --supply codex:gpt-6.2-sol");
    let view = env.ok(
        "commission --tier standard --goal deliver --summary work --idle 2 --formation f-wake --cwd CWD --template solo --seat author --window medium",
    );
    assert_eq!(view["waiting"][0]["timing"]["window"], "medium");
    assert_eq!(
        view["caller"]["target"],
        format!("ws://{}|thread-a", env.hub.address)
    );
    assert_eq!(view["caller"]["instance"], "/isolated");
    until(|| {
        env.hub
            .entries()
            .iter()
            .any(|line| line.contains("turn/start thread-a") && line.contains("settled"))
    });
    let starts = count(&env.hub.entries(), "turn/start");
    assert_eq!(starts, 1);
    assert!(
        env.hub
            .entries()
            .iter()
            .all(|line| { !line.starts_with("turn/") || line.contains("thread-a") })
    );
    env.hub.set("disk");
    let again = env.ok(
        "commission --tier standard --goal deliver --summary work --idle 1 --formation f-disk --cwd CWD --template solo --seat author",
    );
    assert!(again["caller"].is_null());
    assert!(
        again["unavailable"]
            .as_str()
            .expect("note")
            .contains("notLoaded")
    );
    assert_eq!(count(&env.hub.entries(), "turn/start"), starts);
}

#[test]
fn disabled() {
    let env = Env::new("idle");
    env.ok("template set --name solo --supply codex:gpt-6.2-sol");
    let view = env.ok(
        "commission --tier standard --goal deliver --summary work --idle 1 --formation f-none --cwd CWD --template solo --seat author --caller none",
    );
    assert!(view["caller"].is_null());
    assert!(view.get("unavailable").is_none());
    thread::sleep(Duration::from_millis(400));
    assert!(env.hub.entries().is_empty());
}

#[test]
fn uncertainty() {
    let env = Env::new("drop");
    env.ok("template set --name solo --supply codex:gpt-6.2-sol");
    let view = env.ok(
        "commission --tier standard --goal deliver --summary work --idle 1 --formation f-drop --cwd CWD --template solo --seat author",
    );
    assert!(
        view["caller"]["target"]
            .as_str()
            .expect("target")
            .ends_with("|thread-a")
    );
    until(|| {
        env.ok("status --formation f-drop")["caller"]["error"]
            .as_str()
            .is_some_and(|err| err.contains("unknown:"))
    });
    let starts = count(&env.hub.entries(), "turn/start");
    assert_eq!(starts, 1);
    let held = env.ok("status --formation f-drop");
    assert!(held["caller"]["helddigest"]["event"].is_string());
    until(|| {
        env.cmd("serve --formation f-drop --cwd CWD --template solo --idle 0")
            .output()
            .expect("serve")
            .status
            .success()
    });
    assert_eq!(count(&env.hub.entries(), "turn/start"), starts);
    let after = env.ok("status --formation f-drop");
    assert!(
        after["caller"]["error"]
            .as_str()
            .expect("err")
            .contains("unknown:")
    );
}

#[test]
fn separate() {
    let env = Env::new("mixed");
    env.ok("template set --name solo --supply codex:gpt-6.2-sol");
    env.ok("commission --tier standard --goal deliver --summary work --idle 1 --formation f-mixed --cwd CWD --template solo --seat author");
    until(|| {
        env.ok("status --formation f-mixed")["caller"]["helddigest"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("unknown:"))
    });
    until(|| {
        env.cmd("serve --formation f-mixed --cwd CWD --template solo --idle 0")
            .output()
            .unwrap()
            .status
            .success()
    });
    let view = env.ok("status --formation f-mixed");
    let caller = &view["caller"];
    assert_eq!(caller["held"]["event"], 1);
    assert!(
        caller["held"]["reason"]
            .as_str()
            .unwrap()
            .contains("rejected:")
    );
    assert!(caller["helddigest"]["event"].is_string());
    assert!(
        caller["helddigest"]["reason"]
            .as_str()
            .unwrap()
            .contains("unknown:")
    );
    assert_eq!(caller["cursor"], 0);
    assert!(caller["digest"].is_null());
    assert_eq!(count(&env.hub.entries(), "turn/start"), 2);
}

fn resumed(mode: &'static str) -> (Env, u64) {
    use hanlin::model::{Delivery, Observation};
    use hanlin::store::Store;
    use std::time::SystemTime;

    let env = Env::new(mode);
    env.ok("template set --name solo --supply codex:gpt-6.2-sol");
    env.ok("formation create --id f --goal deliver --seat author:author --caller auto");
    let binding = env
        .ok("seat bind --tier standard --formation f --seat author --worker first --template solo")
        ["id"]
        .as_u64()
        .unwrap();
    let id = env.ok("obligation assign --formation f --seat author --summary work --duty implement --window short")["id"].as_u64().unwrap();
    let started = SystemTime::now() - Duration::from_secs(1000);
    Store::mutate(&env.dir.path().join("state"), |s| {
        s.timestamp(
            Observation {
                id: 0,
                formation: "f".into(),
                seat: "author".into(),
                binding,
                obligation: Some(id),
                delivery: Delivery::Started,
                detail: "first dispatch".into(),
                usage: None,
                elapsed: None,
                at: None,
            },
            started,
        )?;
        s.release("f", "author", binding)
    })
    .unwrap();
    let serve = "serve --formation f --cwd CWD --template solo --idle 0";
    env.ok(serve);
    env.ok(serve);
    (env, id)
}

#[test]
fn overdue() {
    let (env, id) = resumed("idle");
    let log = env.hub.entries();
    let wakes: Vec<_> = log
        .iter()
        .filter(|line| line.starts_with("turn/start thread-a"))
        .collect();
    assert_eq!(wakes.len(), 2);
    let reminder = wakes[0];
    for detail in [
        "Formation `f`",
        "seat `author`",
        &format!("obligation #{id}"),
        "Expected 15 min",
        "elapsed ",
        " s since started",
    ] {
        assert!(reminder.contains(detail), "{reminder}");
    }
    assert!(wakes[1].contains("settled"));
    let view = env.ok("status --formation f");
    assert_eq!(view["reviews"][0]["state"], "submitted");
    assert_eq!(
        view["caller"]["cursor"],
        view["reviews"][0]["timing"]["notice"]
    );
}

#[test]
fn watermark() {
    let (env, _) = resumed("drop");
    let view = env.ok("status --formation f");
    let caller = &view["caller"];
    assert_eq!(
        caller["held"]["event"],
        view["reviews"][0]["timing"]["notice"]
    );
    assert!(
        caller["held"]["reason"]
            .as_str()
            .unwrap()
            .contains("unknown:")
    );
    assert_eq!(caller["cursor"], 0);
    assert_eq!(view["reviews"][0]["state"], "submitted");
    assert_eq!(count(&env.hub.entries(), "turn/start"), 2);
}
