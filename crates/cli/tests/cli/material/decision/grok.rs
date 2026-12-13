use super::Env;
use serde_json::Value;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

pub(super) const WORKER: &str = r#"import json, os, sys, threading, time
from pathlib import Path

root = Path(os.environ["HANLIN_TEST_DECISION"])
ids = []
def send(value):
    print(json.dumps(value), flush=True)

def reply(id, result):
    send({"jsonrpc": "2.0", "id": id, "result": result})

def finish(prefix):
    gate = root / (prefix + "reply-order")
    while not gate.exists():
        time.sleep(0.01)
    for index in json.loads(gate.read_text()):
        reply(ids[index - 1], {"stopReason": "end_turn"})

prefix = ""
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        reply(msg["id"], {"protocolVersion": 1})
    elif method in ("session/new", "session/load"):
        if (root / "connections").exists():
            prefix = "replacement-"
        with (root / "connections").open("a") as log:
            log.write("connected\n")
        threading.Thread(target=finish, args=(prefix,), daemon=True).start()
        reply(msg["id"], {"sessionId": "decision-flight"})
    elif method in ("session/set_model", "session/set_config_option"):
        reply(msg["id"], {})
    elif method == "session/prompt":
        ids.append(msg["id"])
        prompt = msg["params"]["prompt"][0]["text"]
        if len(ids) == 1:
            send({"jsonrpc": "2.0", "method": "session/update", "params": {
                "sessionId": "decision-flight", "update": {"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "started"}}}})
        path = root / (prefix + "input-" + str(len(ids)))
        path.with_suffix(".tmp").write_text(prompt)
        path.with_suffix(".tmp").replace(path)
"#;

impl Env {
    pub(super) fn lease(&self, seat: &str, worker: &str) -> String {
        self.run(&[
            "seat",
            "bind",
            "--formation",
            "wave",
            "--seat",
            seat,
            "--worker",
            worker,
            "--template",
            "solo",
            "--tier",
            "standard",
            "--entry",
            "grok-acp",
        ])["id"]
            .to_string()
    }

    pub(super) fn release(&self, name: &str, order: &str) {
        let gate = self.root.path().join(name);
        fs::write(gate.with_extension("tmp"), order).expect("write response order");
        fs::rename(gate.with_extension("tmp"), gate).expect("release responses");
    }

    pub(super) fn complete(&self, binding: &str) {
        let binding: u64 = binding.parse().expect("binding ID");
        let start = Instant::now();
        while !self.book()["observations"]
            .as_array()
            .expect("observations")
            .iter()
            .any(|ob| ob["delivery"] == "completed" && ob["binding"] == binding)
        {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "missing completion"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn book(&self) -> Value {
        serde_json::from_slice(&self.ledger()).expect("ledger JSON")
    }

    pub(super) fn create(&self, name: &str, body: &str) {
        self.run(&[
            "material",
            "create",
            "--formation",
            "wave",
            "--author",
            "coordinator",
            "--name",
            name,
            "--body",
            body,
        ]);
    }

    pub(super) fn select(&self, base: &str, reference: &str) {
        self.run(&[
            "material",
            "decision",
            "set",
            "--formation",
            "wave",
            "--base",
            base,
            "--reference",
            reference,
        ]);
    }

    pub(super) fn post(&self, key: &str, body: &str) -> Value {
        self.run(&[
            "post",
            "--formation",
            "wave",
            "--author",
            "coordinator",
            "--key",
            key,
            "--body",
            body,
            "--mention",
            "alpha",
        ])
    }
}
