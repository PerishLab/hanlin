use super::{CLOSE, Env};
use hanlin::board::{Review, Submit};
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::process::{Child, Command, Stdio};

pub(super) const WORKER: &str = r#"
import json, os, pathlib, re, subprocess, sys, time

root = pathlib.Path(os.environ["HANLIN_REVIEW_FIXTURE"])
mode = os.environ.get("HANLIN_REVIEW_MODE", "silent")
observer = "HANLIN_OBSERVER" in os.environ
if observer:
    with (root / "boots").open("a") as out:
        print(pathlib.Path.cwd(), file=out)
    if (root / "fail").exists():
        sys.exit("pre-send fixture failure")
    if mode == "cold":
        time.sleep(40)

def hold():
    end = time.monotonic() + 32
    while not (root / "release").exists() and time.monotonic() < end:
        time.sleep(.02)

def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)

def contrast_report(history, commands):
    # This fixture supplies a canned report from the two expected native receipts.
    scopes = json.loads(subprocess.check_output(commands["Material"] + ["scope@1"]))
    assert scopes["body"] == "first:15-files;recheck:2-changed-files"
    rows = [row for row in history["observations"]
            if row["seat"] == "verifier" and row["delivery"] == "completed"]
    if len(rows) != 2 or "usage" not in rows[1]:
        return None
    before, after = rows
    assert before["binding"] == after["binding"]
    assert (before["elapsed_ms"], after["elapsed_ms"]) == (206390, 43706)
    assert (before["usage"]["total"], after["usage"]["total"]) == (412871, 414222)
    return (f"Binding #{before['binding']} reviewed 15 files and rechecked 2 changed files. "
            "Turn elapsed 206390 to 43706 ms (-162684 ms); total 412871 to 414222 tokens (+1351 tokens). "
            "Scope differs. CPU, other resources and cost unknown. "
            f"Verify Obligations #{before['obligation']} and #{after['obligation']}; "
            f"Observations #{before['id']} and #{after['id']}.")

for raw in sys.stdin:
    message = json.loads(raw)
    method = message["method"]
    if method != "session/prompt":
        replies = {"initialize": {"protocolVersion": 1}, "session/new": {"sessionId": "resident"}}
        send(id=message["id"], result=replies.get(method, {}))
        continue
    prompt = message["params"]["prompt"][0]["text"]
    if observer:
        if mode == "permission":
            send(id="review-tool", method="session/request_permission", params={"options": [
                {"optionId": "deny", "kind": "reject_once"},
                {"optionId": "allow_once", "kind": "allow_once"},
            ]})
            reply = json.loads(sys.stdin.readline())
            assert reply["id"] == "review-tool"
            outcome = reply["result"]["outcome"]
            if outcome["outcome"] == "cancelled":
                continue
            assert outcome == {"outcome": "selected", "optionId": "allow_once"}
        commands = {}
        for line in prompt.splitlines():
            label, sep, argv = line.partition(" argv: ")
            if sep and label in ("Evidence", "Material", "Report"):
                commands[label] = json.loads(argv)
        evidence = subprocess.check_output(commands["Evidence"]) if mode != "no-evidence" else b""
        if mode == "findings":
            guarded = commands["Evidence"][:4] + ["inbox", "--formation", "watch", "--reader", "coordinator", "--ack"]
            assert subprocess.run(guarded, capture_output=True).returncode != 0
        (root / "prompt.txt").write_text(prompt, encoding="utf-8")
        (root / "report-argv.json").write_text(json.dumps(commands["Report"]), encoding="utf-8")
        (root / "evidence.json").write_bytes(evidence)
        with (root / "requests").open("a") as out:
            print("received", file=out)
        if mode == "unknown":
            sys.exit(0)
        if mode in ("hold", "hold-silent", "report-hold"):
            send(method="session/update", params={"sessionId": "resident"})
        if mode in ("hold", "hold-silent"):
            hold()
        body = None
        if mode in ("findings", "hold") or mode.startswith("report-"):
            history = json.loads(evidence)
            oid = history["obligations"][0]["id"]
            body = f"Simulated report receipt for Obligation #{oid}."
        if mode == "contrast":
            body = contrast_report(json.loads(evidence), commands)
        if body is not None:
            command = commands["Report"] + [body]
            (root / "late.json").write_text(json.dumps(command), encoding="utf-8")
            subprocess.run(command, check=True)
        if mode == "report-hold":
            hold()
        if mode == "report-disconnect":
            sys.exit(0)
        if mode == "report-failure":
            send(id=message["id"], error={"code": -32603, "message": "fixture turn failed"})
            continue
    else:
        command = re.search(r"`([^`]+obligation submit[^`]+)`", prompt).group(1)
        subprocess.run(command.replace("<concise-result-or-path>", "artifact"), shell=True, check=True)
    send(id=message["id"], result={"stopReason": "end_turn", "usage": {"outputTokens": 1}})
"#;

pub(super) fn setup(extra: &str) -> (Env, u64) {
    let env = Env::new("observer-caller", true);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    let view = env.ok(&mut env.comm(
        "watch",
        "author",
        "solo",
        &format!("--no-serve --no-origin --caller none {extra}"),
    ));
    (env, view["waiting"][0]["id"].as_u64().unwrap())
}

impl Env {
    pub(super) fn mock(&self, command: &str, mode: &str) -> Command {
        let mut cmd = self.command(command);
        cmd.env("HANLIN_REVIEW_FIXTURE", self.0.path())
            .env("HANLIN_REVIEW_MODE", mode);
        cmd
    }

    pub(super) fn launch(&self, mode: &str) -> Child {
        self.mock(CLOSE, mode)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    pub(super) fn bind(&self) -> u64 {
        self.run("seat bind --formation watch --seat author --worker fixture --template solo --tier standard --cwd CWD")["id"].as_u64().unwrap()
    }

    pub(super) fn approve(&self, obligation: u64, binding: Option<u64>) {
        Store::mutate(&self.p("state"), |s| {
            if let Some(binding) = binding {
                s.submit(Submit {
                    obligation,
                    binding,
                    artifact: "result".into(),
                    post: None,
                })?;
            }
            s.judge(Review {
                obligation,
                binding: None,
                approved: true,
                detail: "accepted".into(),
                repair: None,
            })?;
            Ok(())
        })
        .unwrap();
    }

    pub(super) fn edit(&self, change: impl FnOnce(&mut Value)) {
        let path = self.p("state/ledger.json");
        let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        change(&mut data);
        fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    }

    pub(super) fn duration(&self, first: u64, elapsed: u64, delay: u64) {
        self.edit(|data| {
            let form = &mut data["formations"]["watch"];
            let end = form["business_settled_at"].as_u64().unwrap() - delay;
            form["business_settled_at"] = end.into();
            data["obligations"][first.to_string()]["created"] = (end - elapsed).into();
        });
    }

    pub(super) fn requests(&self) -> usize {
        fs::read_to_string(self.p("requests"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

pub(super) fn closed(child: Child) -> Value {
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
