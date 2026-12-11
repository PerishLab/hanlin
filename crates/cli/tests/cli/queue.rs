use super::tokens::{Setup, boot, done, trail, until};
use super::*;
use std::fs;

#[cfg(unix)]
const MIX: &str = r#"import json, os, re, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
def note(n):
    send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":n,"totalTokens":n}}}})
n=0; tid=None; cmd=None; held=[]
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
        if n==1: note(12)
        else:
            open("t2.body","w").write(text)
            note(20)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
    elif meth=="turn/steer":
        held.append((rid, m["params"]["input"][0]["text"]))
        open("s%d.seen"%len(held),"w").write("1")
        if len(held)==2:
            subprocess.run(cmd, shell=True, check=True)
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
            send({"jsonrpc":"2.0","id":held[0][0],"error":{"code":-32000,"message":"steer rejected"}})
            send({"jsonrpc":"2.0","id":held[1][0],"result":{}})
"#;

#[cfg(unix)]
const RATE: &str = r#"import json, os, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
def note(n):
    send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":n,"totalTokens":n}}}})
err={"rate":"subscription rate limit reached","auth":"login required","fail":"internal boom"}
msg=err.get(os.environ.get("HANLIN_MOCK_MODE","rate"), err["rate"])
n=0
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; open("t%d.seen"%n,"w").write("1")
        if n==1:
            send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":"t1"}}})
            note(12)
        elif n==2:
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":"t1","status":"completed"}}})
            send({"jsonrpc":"2.0","id":rid,"error":{"code":-32000,"message":msg}})
    elif meth=="turn/steer":
        send({"jsonrpc":"2.0","id":rid,"error":{"code":-32000,"message":"steer rejected"}})
"#;

#[cfg(unix)]
fn start(h: &Host, form: &str, script: &str, mode: &str) {
    let path = h._dir.path().join("codex.py");
    fs::write(&path, script).expect("script");
    boot(
        h,
        Setup {
            form,
            supply: "codex:gpt-6.2-sol",
            key: "HANLIN_MOCK_CODEX",
            script: &path,
            mode,
        },
    );
}

#[cfg(unix)]
fn halt(form: &str, mode: &str, kind: &str) -> Host {
    let h = Host::new(true);
    start(&h, form, RATE, mode);
    until(|| h.work.join("t1.seen").exists());
    h.run(&format!(
        "post|--formation|{form}|--author|coordinator|--key|steer-1|--body|go|--mention|author"
    ));
    let view = h.run(&format!("wait|--formation|{form}|--settled|--timeout|15"));
    assert_eq!(view["unknowns"][0]["delivery"], kind);
    assert_eq!(view["waiting"].as_array().expect("w").len(), 1);
    assert_eq!(
        trail(&h.home),
        vec![
            ("queued".into(), None),
            ("started".into(), None),
            ("queued".into(), None),
            ("completed".into(), Some(12)),
            (kind.into(), None),
        ]
    );
    assert!(!h.work.join("t3.seen").exists());
    h
}

#[cfg(unix)]
#[test]
fn mixed() {
    let h = Host::new(true);
    start(&h, "mixed", MIX, "hold");
    until(|| h.work.join("t1.seen").exists());
    h.run("post|--formation|mixed|--author|coordinator|--key|steer-1|--body|alpha-steer|--mention|author");
    h.run("post|--formation|mixed|--author|coordinator|--key|steer-2|--body|beta-steer|--mention|author");
    until(|| done(&h.home).len() >= 2);
    let view = h.run("wait|--formation|mixed|--settled|--timeout|15");
    assert!(view["waiting"].as_array().expect("w").is_empty());
    assert_eq!(
        trail(&h.home),
        vec![
            ("queued".into(), None),
            ("started".into(), None),
            ("queued".into(), None),
            ("queued".into(), None),
            ("accepted".into(), None),
            ("completed".into(), Some(12)),
            ("started".into(), None),
            ("completed".into(), Some(8)),
        ]
    );
    let body = fs::read_to_string(h.work.join("t2.body")).expect("body");
    assert!(body.contains("alpha-steer"), "{body}");
    assert!(!body.contains("beta-steer"), "{body}");
}

#[cfg(unix)]
#[test]
fn limited() {
    let h = halt("limit", "rate", "limited");
    let report = h.run("usage|--formation|limit");
    assert_eq!(report["completed"], 1);
    assert_eq!(report["reported"], 1);
    assert_eq!(report["limited"], 1);
}

#[cfg(unix)]
#[test]
fn authed() {
    halt("authn", "auth", "auth");
}

#[cfg(unix)]
#[test]
fn faulted() {
    halt("fault", "fail", "failed");
}
