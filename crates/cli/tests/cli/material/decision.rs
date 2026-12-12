#[path = "decision/correction.rs"]
mod correction;

use super::Env;
use serde_json::Value;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

const AGY: &str = r#"import json, os, re, sys, time
from pathlib import Path

root = Path(os.environ["HANLIN_TEST_DECISION"])
def wait(path):
    deadline = time.monotonic() + 20
    while not path.exists():
        assert time.monotonic() < deadline, path
        time.sleep(0.02)

for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    result = {}
    if method == "initialize":
        result = {"protocolVersion": 1}
    elif method in ("session/new", "session/load"):
        try:
            (root / "author-session").mkdir()
            session = "author"
        except FileExistsError:
            session = "verifier"
            wait(root / "verify-ready")
        result = {"sessionId": session}
    elif method == "session/prompt":
        prompt = msg["params"]["prompt"][0]["text"]
        duty = re.search(r"- Duty: (\w+)", prompt).group(1)
        path = root / duty
        number = 1
        while path.exists():
            number += 1
            path = root / (duty + "-" + str(number))
        path.with_suffix(".tmp").write_text(prompt)
        path.with_suffix(".tmp").replace(path)
        wait(path.with_suffix(".done"))
        result = {"stopReason": "end_turn"}
    if "id" in msg:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;

#[test]
fn handoff() {
    let env = Env::new();
    env.template();
    env.run(&[
        "formation",
        "create",
        "--id",
        "wave",
        "--goal",
        "ship",
        "--seat",
        "author:author",
        "--seat",
        "verifier:verifier",
        "--caller",
        "none",
        "--no-observer",
    ]);
    let author = env.bind("author", "first");
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--name",
        "scope",
        "--body",
        "MATERIAL ONE",
    ]);
    env.run(&[
        "material",
        "decision",
        "set",
        "--formation",
        "wave",
        "--reference",
        "scope@1",
        "--base",
        "0",
    ]);
    let task = "Original requirements [[material:scope@1]]";
    let delivery = env.run(&[
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "author",
        "--duty",
        "implement",
        "--summary",
        task,
    ])["id"]
        .to_string();
    let worker = env.root.path().join("decision.py");
    fs::write(&worker, AGY).expect("write mock");
    let mut runner = env
        .command(&[
            "serve",
            "--formation",
            "wave",
            "--cwd",
            ".",
            "--template",
            "solo",
            "--idle",
            "2",
        ])
        .env("HANLIN_MOCK_AGY", worker)
        .env("HANLIN_TEST_DECISION", env.root.path())
        .spawn()
        .expect("run mock daemon");

    let first = env.prompt("Implement");
    assert!(first.contains("- Current common decision: [[material:scope@1]]"));
    env.revise("1", "MATERIAL TWO");
    let submit = env.run(&[
        "obligation",
        "submit",
        "--obligation",
        &delivery,
        "--binding",
        &author,
        "--artifact",
        "tree-v1",
        "--basis",
        "scope@2",
    ]);
    assert_eq!(submit["summary"], task);
    assert_eq!(submit["decision_basis"]["declared"][0], "scope@2");
    assert_eq!(submit["decision_basis"]["current_at_submission"], "scope@2");
    env.revise("2", "MATERIAL THREE");
    env.signal("Implement.done");
    env.signal("verify-ready");

    let review = env.prompt("Verify");
    assert!(review.contains(&format!("- Original assignment #{delivery}: {task}")));
    assert!(review.contains(&format!(
        "- Declared submission basis for #{delivery}: [[material:scope@2]]"
    )));
    assert!(review.contains("- Common decision at submission: [[material:scope@2]]"));
    assert!(review.contains("- Current common decision: [[material:scope@3]]"));
    assert!(review.contains("declared basis lacks the current common decision revision"));
    assert!(review.contains("- Target artifact: tree-v1"));
    assert!(!review.contains("MATERIAL "));
    let view = env.status();
    let verify = pending(&view, "verify");
    assert_eq!(verify["against"].to_string(), delivery);
    assert_eq!(
        verify["decision_dispatches"][0]["decision"]["reference"],
        "scope@3"
    );
    let reviewer = binding(&view, "verifier");
    env.run(&[
        "obligation",
        "judge",
        "--obligation",
        &verify["id"].to_string(),
        "--binding",
        &reviewer,
        "--approved",
        "false",
        "--detail",
        "fix concrete review finding",
        "--repair",
        "author",
    ]);
    env.signal("Verify.done");

    let repair = env.prompt("Repair");
    assert!(repair.contains("fix concrete review finding"));
    assert!(repair.contains(&format!("- Original assignment #{delivery}: {task}")));
    assert!(repair.contains("- Common decision at submission: [[material:scope@2]]"));
    assert!(repair.contains("- Current common decision: [[material:scope@3]]"));
    let view = env.status();
    let fix = pending(&view, "repair")["id"].to_string();
    assert_eq!(binding(&view, "author"), author);
    env.revise("3", "MATERIAL FOUR");
    let repaired = env.run(&[
        "obligation",
        "submit",
        "--obligation",
        &fix,
        "--binding",
        &author,
        "--artifact",
        "tree-v2 cites [[material:scope@3]]",
    ]);
    assert_eq!(
        repaired["decision_basis"]["declared"],
        serde_json::json!([])
    );
    assert_eq!(
        repaired["decision_basis"]["current_at_submission"],
        "scope@4"
    );
    assert_eq!(
        repaired["decision_dispatches"][0]["decision"]["reference"],
        "scope@3"
    );
    env.signal("Repair.done");

    let renewed = env.prompt("Verify-2");
    assert!(renewed.contains(&format!("- Original assignment #{delivery}: {task}")));
    assert!(renewed.contains(&format!(
        "- Declared submission basis for #{fix}: none declared"
    )));
    assert!(renewed.contains("- Common decision at submission: [[material:scope@4]]"));
    assert!(renewed.contains("- Current common decision: [[material:scope@4]]"));
    let view = env.status();
    let verify = pending(&view, "verify");
    assert_eq!(binding(&view, "verifier"), reviewer);
    assert_eq!(verify["against"].to_string(), fix);
    env.run(&[
        "obligation",
        "judge",
        "--obligation",
        &verify["id"].to_string(),
        "--binding",
        &reviewer,
        "--approved",
        "true",
        "--detail",
        "checked",
    ]);
    env.signal("Verify-2.done");

    let review = env.correct(&fix, &author, &reviewer);
    assert!(review.contains(&format!("- Original assignment #{delivery}: {task}")));
    assert!(review.contains("- Current common decision: [[material:scope@4]]"));

    env.run(&["formation", "close", "--id", "wave"]);
    assert!(runner.wait().expect("daemon exit").success());

    let after = env.status();
    let history = after["reviews"].as_array().expect("historical obligations");
    let first = history
        .iter()
        .find(|ob| ob["id"] == submit["id"])
        .expect("first delivery");
    assert_eq!(first["summary"], task);
    assert_eq!(first["decision_basis"], submit["decision_basis"]);
    assert_eq!(
        first["decision_dispatches"][0]["decision"]["reference"],
        "scope@1"
    );
    assert_eq!(super::read(&env, "wave", "scope@1")["body"], "MATERIAL ONE");
}

fn pending<'a>(view: &'a Value, duty: &str) -> &'a Value {
    view["waiting"]
        .as_array()
        .expect("waiting")
        .iter()
        .find(|ob| ob["duty"] == duty)
        .expect("pending obligation")
}

fn binding(view: &Value, name: &str) -> String {
    let slot = view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|seat| seat["seat"] == name)
        .expect("seat");
    slot["active"]["id"].to_string()
}

impl Env {
    fn revise(&self, base: &str, body: &str) {
        self.run(&[
            "material",
            "update",
            "--formation",
            "wave",
            "--author",
            "coordinator",
            "--name",
            "scope",
            "--base",
            base,
            "--body",
            body,
        ]);
    }

    fn status(&self) -> Value {
        self.run(&["status", "--formation", "wave"])
    }

    fn signal(&self, name: &str) {
        fs::write(self.root.path().join(name), "").expect("signal mock");
    }

    fn prompt(&self, duty: &str) -> String {
        let path = self.root.path().join(duty);
        let start = Instant::now();
        loop {
            if let Ok(text) = fs::read_to_string(&path) {
                return text;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "missing {duty} prompt"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}
