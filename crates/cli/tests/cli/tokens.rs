use super::*;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
const CODEX: &str = r#"import json, os, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
def note(n):
    send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":n,"totalTokens":n}}}})
n=0; tid=None; cmd=None
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        text=m["params"]["input"][0]["text"]
        hit=re.search(r"`([^`]+obligation submit[^`]+)`", text); assert hit, text
        cmd=hit.group(1).replace("<concise-result-or-path>", "a%d"%n)
        open("t%d.seen"%n,"w").write("1")
        if n==1: note(10)
        elif n==2:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
        elif n==3:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed","usage":{"totalTokens":3}}}})
        else:
            note(20)
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
    elif meth=="turn/steer":
        send({"jsonrpc":"2.0","id":rid,"result":{}})
        note(12); subprocess.run(cmd, shell=True, check=True)
        send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
"#;

#[cfg(unix)]
const DENY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
def note(n):
    send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":n,"totalTokens":n}}}})
n=0; tid=None; cmd=None
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        text=m["params"]["input"][0]["text"]
        hit=re.search(r"`([^`]+obligation submit[^`]+)`", text)
        if hit: cmd=hit.group(1).replace("<concise-result-or-path>", "a%d"%n)
        open("t%d.seen"%n,"w").write("1")
        if n==1:
            note(12)
            subprocess.run(cmd, shell=True, check=True)
        else:
            note(20)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
    elif meth=="turn/steer":
        time.sleep(0.25)
        send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
        send({"jsonrpc":"2.0","id":rid,"error":{"code":-32000,"message":"steer rejected"}})
"#;

#[cfg(unix)]
const AGY: &str = r#"import json, os, re, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
mode, n, cmd = os.environ.get("HANLIN_MOCK_MODE","hold"), 0, None
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1}})
    elif meth in ("session/new","session/load"): send({"jsonrpc":"2.0","id":rid,"result":{"sessionId":"a1"}})
    elif meth=="session/set_model": send({"jsonrpc":"2.0","id":rid,"result":{}})
    elif meth=="session/prompt":
        n+=1; text=m["params"]["prompt"][0]["text"]
        hit=re.search(r"`([^`]+obligation submit[^`]+)`", text)
        if hit: cmd=hit.group(1).replace("<concise-result-or-path>", "a%d"%n)
        if mode=="pair":
            subprocess.run(cmd, shell=True, check=True)
            if n==1: send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"inputTokens":8,"outputTokens":2,"totalTokens":10}}})
            else: send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
        elif n==1:
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"a1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"working"}}}})
            deadline = time.monotonic() + 12
            while not os.path.exists("gate.started"):
                if time.monotonic() >= deadline: raise TimeoutError("daemon did not record Started")
                time.sleep(0.01)
            time.sleep(0.25)
            send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"inputTokens":90,"outputTokens":11,"totalTokens":101}}})
        else:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"inputTokens":4,"outputTokens":3,"totalTokens":7}}})
"#;

#[cfg(unix)]
pub(super) fn until(pred: impl Fn() -> bool) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(12), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(unix)]
pub(super) fn done(home: &Path) -> Vec<Value> {
    let raw = fs::read_to_string(home.join("ledger.json")).expect("ledger");
    let val: Value = serde_json::from_str(&raw).expect("json");
    val["observations"]
        .as_array()
        .expect("obs")
        .iter()
        .filter(|o| o["delivery"] == "completed")
        .cloned()
        .collect()
}

#[cfg(unix)]
pub(super) struct Setup<'a> {
    pub form: &'a str,
    pub supply: &'a str,
    pub key: &'a str,
    pub script: &'a Path,
    pub mode: &'a str,
}

#[cfg(unix)]
pub(super) fn boot(h: &Host, spec: Setup<'_>) {
    h.run(&format!(
        "template|set|--name|solo|--supply|{}",
        spec.supply
    ));
    let out = h
        .command()
        .env(spec.key, spec.script)
        .env("HANLIN_MOCK_MODE", spec.mode)
        .args([
            "--home",
            s(&h.home),
            "--json",
            "commission",
            "--no-observer",
            "--tier",
            "standard",
            "--formation",
            spec.form,
            "--goal",
            "g",
            "--cwd",
        ])
        .arg(&h.work)
        .args(["--template", "solo", "--summary", "s", "--idle", "12"])
        .output()
        .expect("commission");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
fn awaited(h: &Host, form: &str) {
    let view = h.run(&format!("wait|--formation|{form}|--settled|--timeout|15"));
    assert!(view["waiting"].as_array().expect("w").is_empty());
}

#[cfg(unix)]
#[test]
fn codex() {
    let h = Host::new(true);
    let script = h._dir.path().join("codex.py");
    fs::write(&script, CODEX).expect("script");
    boot(
        &h,
        Setup {
            form: "wave",
            supply: "codex:gpt-6.2-sol",
            key: "HANLIN_MOCK_CODEX",
            script: &script,
            mode: "hold",
        },
    );
    until(|| h.work.join("t1.seen").exists());
    h.run("obligation|assign|--formation|wave|--seat|author|--duty|implement|--summary|b");
    h.run("obligation|assign|--formation|wave|--seat|author|--duty|implement|--summary|c");
    h.run("obligation|assign|--formation|wave|--seat|author|--duty|implement|--summary|d");
    h.run("post|--formation|wave|--author|coordinator|--key|steer-1|--body|go|--mention|author");
    awaited(&h, "wave");
    let rows = done(&h.home);
    let totals: Vec<Option<u64>> = rows.iter().map(|o| o["usage"]["total"].as_u64()).collect();
    assert_eq!(totals, vec![Some(12), None, Some(3), Some(5)], "{rows:?}");
    let report = h.run("usage|--formation|wave");
    assert_eq!(report["reported"], 3);
    assert_eq!(report["unreported"], 1);
    assert_eq!(report["tokens"]["total"], 20);
}

#[cfg(unix)]
#[test]
fn agy() {
    let h = Host::new(true);
    let script = h._dir.path().join("agy.py");
    fs::write(&script, AGY).expect("script");
    boot(
        &h,
        Setup {
            form: "hold",
            supply: "agy:gemini-4-argon-medium",
            key: "HANLIN_MOCK_AGY",
            script: &script,
            mode: "hold",
        },
    );
    until(|| {
        trail(&h.home)
            .iter()
            .any(|(delivery, _)| delivery == "started")
    });
    fs::write(h.work.join("gate.started"), "go").expect("release hold");
    awaited(&h, "hold");
    let rows = done(&h.home);
    let totals: Vec<Option<u64>> = rows.iter().map(|o| o["usage"]["total"].as_u64()).collect();
    assert_eq!(totals, vec![Some(101), Some(7)], "{rows:?}");
    let first = rows[0]["elapsed_ms"].as_u64().expect("e1");
    let second = rows[1]["elapsed_ms"].as_u64().expect("e2");
    assert!(first >= 200, "{first}");
    assert!(second < first, "{second} < {first}");
}

#[cfg(unix)]
#[test]
fn prompt() {
    let h = Host::new(true);
    let script = h._dir.path().join("agy.py");
    fs::write(&script, AGY).expect("script");
    boot(
        &h,
        Setup {
            form: "pair",
            supply: "agy:gemini-4-argon-medium",
            key: "HANLIN_MOCK_AGY",
            script: &script,
            mode: "pair",
        },
    );
    h.run("obligation|assign|--formation|pair|--seat|author|--duty|implement|--summary|b");
    awaited(&h, "pair");
    let rows = done(&h.home);
    let totals: Vec<Option<u64>> = rows.iter().map(|o| o["usage"]["total"].as_u64()).collect();
    assert_eq!(totals, vec![Some(10), None], "{rows:?}");
}

#[cfg(unix)]
pub(super) fn trail(home: &Path) -> Vec<(String, Option<u64>)> {
    let raw = fs::read_to_string(home.join("ledger.json")).expect("ledger");
    let val: Value = serde_json::from_str(&raw).expect("json");
    val["observations"]
        .as_array()
        .expect("obs")
        .iter()
        .map(|o| {
            (
                o["delivery"].as_str().unwrap_or("").to_owned(),
                o["usage"]["total"].as_u64(),
            )
        })
        .collect()
}

#[cfg(unix)]
#[test]
fn reject() {
    let h = Host::new(true);
    let script = h._dir.path().join("codex.py");
    fs::write(&script, DENY).expect("script");
    boot(
        &h,
        Setup {
            form: "deny",
            supply: "codex:gpt-6.2-sol",
            key: "HANLIN_MOCK_CODEX",
            script: &script,
            mode: "deny",
        },
    );
    until(|| h.work.join("t1.seen").exists());
    h.run("post|--formation|deny|--author|coordinator|--key|steer-1|--body|go|--mention|author");
    until(|| done(&h.home).len() >= 2);
    awaited(&h, "deny");
    assert_eq!(
        trail(&h.home),
        vec![
            ("queued".into(), None),
            ("started".into(), None),
            ("queued".into(), None),
            ("completed".into(), Some(12)),
            ("started".into(), None),
            ("completed".into(), Some(8)),
        ]
    );
    let rows = done(&h.home);
    let first = rows[0]["elapsed_ms"].as_u64().expect("e1");
    let second = rows[1]["elapsed_ms"].as_u64().expect("e2");
    assert!(first >= 200, "{first}");
    assert!(second < first, "{second} < {first}");
    let report = h.run("usage|--formation|deny");
    assert_eq!(report["reported"], 2);
    assert_eq!(report["tokens"]["total"], 20);
}
