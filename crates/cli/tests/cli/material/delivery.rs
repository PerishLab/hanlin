use super::{Env, value};
use serde_json::Value;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

const AGY: &str = r#"import json, os, re, subprocess, sys
path = os.environ["HANLIN_TEST_PROMPTS"]
first = True
def send(obj): print(json.dumps(obj), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    method = m.get("method")
    result = {}
    if method == "initialize":
        result = {"protocolVersion": 1}
    elif method in ("session/new", "session/load"):
        result = {"sessionId": "material-session"}
    elif method == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        with open(path, "a") as out:
            out.write(json.dumps(text) + "\n")
        if first:
            cmd = re.search(r"`([^`]+obligation block[^`]+)`", text).group(1)
            cmd = cmd.replace("<summary>", "hold for test")
            first = False
        else:
            cmd = re.search(r"`([^`]+obligation submit[^`]+)`", text).group(1)
            cmd = cmd.replace("<concise-result-or-path>", "done")
            cmd = cmd.replace("<concise-answer>", "Confirmed [[material:design@1]]")
        subprocess.run(cmd, shell=True, check=True)
        result = {"stopReason": "end_turn"}
    if "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": result})
"#;

#[test]
fn quiet() {
    let env = Env::new();
    env.template();
    let worker = env.root.path().join("agy.py");
    let log = env.root.path().join("prompts");
    let caller = env.root.path().join("caller.py");
    let callbacks = env.root.path().join("callbacks");
    fs::write(&worker, AGY).expect("write mock");
    fs::write(
        &caller,
        "import os\nwith open(os.environ['HANLIN_TEST_CALLBACKS'], 'a') as log: log.write('callback\\n')\n",
    )
    .expect("write caller mock");
    let mock = |args: &[&str]| {
        let mut cmd = env.command(args);
        cmd.env("HANLIN_MOCK_AGY", &worker)
            .env("HANLIN_MOCK_CALLER", &caller)
            .env("HANLIN_TEST_PROMPTS", &log)
            .env("HANLIN_TEST_CALLBACKS", &callbacks);
        cmd
    };
    let mut commission = mock(&[
        "commission",
        "--caller",
        "none",
        "--no-origin",
        "--formation",
        "wave",
        "--goal",
        "ship",
        "--cwd",
        ".",
        "--template",
        "solo",
        "--tier",
        "standard",
        "--summary",
        "wait for material",
        "--no-serve",
    ]);
    let view = value(
        commission
            .env("ANTIGRAVITY_CONVERSATION_ID", "material-test-upstream")
            .env("HANLIN_AGY_NAMESPACE", "material-test")
            .env("HANLIN_CALLER", "agy:material-test-upstream")
            .output()
            .expect("commission with synthetic upstream"),
    );
    assert_eq!(view.get("caller"), Some(&Value::Null), "{view}");
    assert!(view.get("origin").is_none(), "{view}");
    let mut daemon = mock(&[
        "serve",
        "--formation",
        "wave",
        "--cwd",
        ".",
        "--template",
        "solo",
        "--idle",
        "5",
    ])
    .spawn()
    .expect("start mock daemon");
    let status = || env.run(&["status", "--formation", "wave"]);
    let started = Instant::now();
    loop {
        let view = status();
        if !view["blocked"].as_array().expect("blocked").is_empty()
            && view["seats"][0]["active"]["activity"] == "idle"
        {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{view}");
        thread::sleep(Duration::from_millis(30));
    }
    let count = || fs::read_to_string(&log).expect("prompts").lines().count();
    assert_eq!(count(), 1);
    let before = status();
    let secret = "MATERIAL BODY ".repeat(120);
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--body",
        &secret,
    ]);
    env.run(&[
        "material",
        "decision",
        "set",
        "--formation",
        "wave",
        "--base",
        "0",
        "--reference",
        "design@1",
    ]);
    env.run(&[
        "material",
        "update",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--base",
        "1",
        "--body",
        "updated",
    ]);
    thread::sleep(Duration::from_millis(1100));
    let mut after = status();
    after["revision"] = before["revision"].clone();
    assert_eq!(before["progress"].as_array().expect("progress").len(), 1);
    for key in ["obligation_age_secs", "observation_age_secs"] {
        let initial = &before["progress"][0][key];
        let current = &mut after["progress"][0][key];
        assert!(current.as_u64().expect("age") > initial.as_u64().expect("initial age"));
        *current = initial.clone();
    }
    let initial = &before["escalations"][0];
    let current = &mut after["escalations"][0];
    let start = initial["waiting_seconds"].as_u64().expect("initial wait");
    let elapsed = current["waiting_seconds"].as_u64().expect("current wait");
    assert!(elapsed > start);
    let summary = initial["summary"].as_str().expect("initial summary");
    let wait = format!("等待 {start} 秒");
    assert!(summary.contains(&wait));
    assert_eq!(
        current["summary"],
        summary.replace(&wait, &format!("等待 {elapsed} 秒"))
    );
    current["waiting_seconds"] = initial["waiting_seconds"].clone();
    current["summary"] = initial["summary"].clone();
    assert_eq!(after, before);
    assert_eq!(count(), 1);

    let reference = "[[material:design@1]]";
    let body = format!("{}{reference}", "a".repeat(1024 - reference.len()));
    let post = mock(&[
        "post",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--key",
        "resume",
        "--mention",
        "author",
        "--reply",
        "--body",
        &body,
    ])
    .output()
    .expect("post with mock delivery");
    value(post);
    let view = env.run(&[
        "wait",
        "--formation",
        "wave",
        "--settled",
        "--timeout",
        "10",
    ]);
    assert!(
        view["waiting"].as_array().expect("waiting").is_empty(),
        "{view}"
    );
    assert!(
        view["blocked"].as_array().expect("blocked").is_empty(),
        "{view}"
    );
    assert!(
        view["unknowns"].as_array().expect("unknowns").is_empty(),
        "{view}"
    );
    assert_eq!(count(), 3);
    let prompts = fs::read_to_string(log).expect("prompts");
    assert!(!prompts.contains("MATERIAL BODY"));
    assert_eq!(
        prompts
            .lines()
            .filter(|line| line.contains("Current common decision: [[material:design@2]]"))
            .count(),
        2
    );
    assert_eq!(
        prompts
            .lines()
            .skip(1)
            .filter(|line| line.contains(reference))
            .count(),
        2
    );
    let posts = env.run(&["inbox", "--formation", "wave", "--reader", "author"]);
    let posts: &[Value] = posts["posts"].as_array().expect("posts");
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[1]["body"], "Confirmed [[material:design@1]]");
    let reviews = view["reviews"].as_array().expect("reviews");
    let implement = reviews
        .iter()
        .find(|ob| ob["duty"] == "implement")
        .expect("implement");
    env.run(&[
        "obligation",
        "judge",
        "--obligation",
        &implement["id"].to_string(),
        "--approved",
        "true",
        "--detail",
        "ok",
    ]);
    env.run(&["formation", "close", "--id", "wave"]);
    assert!(daemon.wait().expect("wait for daemon").success());
    assert!(!callbacks.exists(), "unexpected upstream callback");
}
