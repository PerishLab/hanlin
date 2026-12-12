pub(super) const AGENT: &str = r#"import json
from pathlib import Path
import re
import subprocess
import sys
import time

log = Path(sys.argv[sys.argv.index("--log-file") + 1])
mode = Path("mode").read_text().strip()
quota = "Individual quota reached."


def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)


for raw in sys.stdin:
    message = json.loads(raw)
    request, method = message.get("id"), message["method"]
    if method == "initialize":
        send(id=request, result={"protocolVersion": 1})
    elif method in ("session/new", "session/load"):
        send(id=request, result={"sessionId": "agy-1"})
    elif method == "session/set_model":
        send(id=request, result={"modelId": message["params"]["modelId"]})
    elif method == "session/prompt":
        prompt = message["params"]["prompt"][0]["text"]
        observer = "Incremental ledger delta" in prompt
        name = "observer.turns" if observer else "agy.turns"
        with Path(name).open("a") as turns:
            turns.write("prompt\n")
        if mode == "unknown":
            sys.exit(0)
        if mode == "short":
            send(id=request, error={"code": 429, "message": "rate limit reached"})
            continue
        if mode == "auth":
            send(id=request, error={"code": 403, "message": "permission denied"})
            continue
        if mode in ("partial", "unknown-reset", "quota") or (observer and mode == "observer-quota"):
            if mode == "partial":
                Path("tracked.txt").write_text("partial work\n")
            duration = "" if mode == "unknown-reset" else " Resets in 1h."
            notice = quota + duration
            with log.open("a", encoding="utf8") as report:
                report.write(
                    "E1212 00:00:00.000000 1 errorreport.go:10] "
                    "agent executor error: generating and executing: transport error "
                    f"(ResourceExhausted, HTTP 429): {notice}: RESOURCE_EXHAUSTED (code 429): {notice}\n"
                )
        elif mode == "pause":
            Path("tracked.txt").write_text("partial work\n")
            command = re.search(r"`([^`]+obligation block[^`]+)`", prompt).group(1)
            subprocess.run(command.replace("<summary>", "waiting"), shell=True, check=True)
        elif not observer:
            while mode in ("hold", "observer-quota") and not Path("complete").exists():
                if not Path("mode").exists():
                    sys.exit(0)
                time.sleep(0.02)
            command = re.search(r"`([^`]+obligation submit[^`]+)`", prompt).group(1)
            subprocess.run(
                command.replace("<concise-result-or-path>", "artifact:agy"),
                shell=True,
                check=True,
            )
        send(id=request, result={"stopReason": "end_turn", "usage": {"outputTokens": 2}})
"#;

pub(super) const APP: &str = r#"import json
from pathlib import Path
import re
import subprocess
import sys
import time


def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)


for raw in sys.stdin:
    message = json.loads(raw)
    request, method = message.get("id"), message["method"]
    if method == "initialize":
        send(id=request, result={"userAgent": "mock"})
    elif method in ("thread/start", "thread/resume"):
        send(id=request, result={"thread": {"id": "thread-1"}})
    elif method == "turn/start":
        with Path("codex.turns").open("a") as turns:
            turns.write("prompt\n")
        send(id=request, result={"turn": {"id": "turn-1"}})
        while Path("mode").read_text().strip() == "observer-trial" and not Path("complete").exists():
            time.sleep(0.02)
        prompt = message["params"]["input"][0]["text"]
        command = re.search(r"`([^`]+obligation submit[^`]+)`", prompt).group(1)
        subprocess.run(
            command.replace("<concise-result-or-path>", "artifact:codex"),
            shell=True,
            check=True,
        )
        send(method="turn/completed", params={
            "threadId": "thread-1", "turn": {"id": "turn-1", "status": "completed"}
        })
"#;
