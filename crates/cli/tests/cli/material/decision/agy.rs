use super::Env;
use std::fs;
use std::process::Child;

const AGY: &str = r#"import json, os, re, sys, threading, time
from pathlib import Path

root = Path(os.environ["HANLIN_TEST_DECISION"])
def wait(path):
    deadline = time.monotonic() + 20
    while not path.exists():
        assert time.monotonic() < deadline, path
        time.sleep(0.02)

gate = threading.Lock()
active = None

def finish(path, state):
    wait(path.with_suffix(".done"))
    with gate:
        state[2] = True
        reply(state[0])

def reply(id):
    print(json.dumps({"jsonrpc": "2.0", "id": id,
                      "result": {"stopReason": "end_turn"}}), flush=True)

def publish(path, text):
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(text)
    tmp.replace(path)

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
        if prompt.startswith("Hanlin common decision changed"):
            with gate:
                active[0] = msg["id"]
                publish(active[1].with_suffix(".notice"), prompt)
                if active[2]:
                    reply(msg["id"])
            continue
        duty = re.search(r"- Duty: (\w+)", prompt).group(1)
        path = root / duty
        number = 1
        while path.exists():
            number += 1
            path = root / (duty + "-" + str(number))
        active = [msg["id"], path, False]
        publish(path, prompt)
        threading.Thread(target=finish, args=(path, active), daemon=True).start()
        continue
    if "id" in msg:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
"#;

impl Env {
    pub(super) fn prepare(&self) -> String {
        self.template();
        self.run(&[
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
        self.create("scope", "MATERIAL ONE");
        self.select("0", "scope@1");
        self.bind("author", "first")
    }

    pub(super) fn daemon(&self) -> Child {
        let worker = self.root.path().join("decision.py");
        fs::write(&worker, AGY).expect("write mock");
        self.command(&[
            "serve",
            "--formation",
            "wave",
            "--template",
            "solo",
            "--idle",
            "2",
            "--cwd",
        ])
        .arg(self.root.path())
        .current_dir(self.root.path())
        .env("HANLIN_MOCK_AGY", worker)
        .env("HANLIN_TEST_DECISION", self.root.path())
        .spawn()
        .expect("run mock daemon")
    }
}
