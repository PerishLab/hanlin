use super::{boot, event, lockenv, next};
use hanlin::adaptor::{Event, Session};
use hanlin::model::{Policy, Usage, Vendor};
use std::fs;
use tempfile::tempdir;

fn full() -> Usage {
    Usage {
        input: Some(40),
        cached: Some(1),
        output: Some(2),
        reasoning: Some(3),
        written: None,
        total: Some(40),
    }
}

fn later() -> Usage {
    Usage {
        input: Some(15),
        cached: Some(0),
        output: Some(0),
        reasoning: Some(0),
        written: None,
        total: Some(15),
    }
}

fn prompt() -> Usage {
    Usage {
        input: Some(3),
        cached: Some(1),
        output: Some(4),
        reasoning: Some(2),
        written: None,
        total: Some(10),
    }
}

fn meta() -> Usage {
    Usage {
        input: Some(5),
        cached: Some(1),
        output: Some(6),
        reasoning: Some(2),
        written: None,
        total: Some(14),
    }
}

#[test]
fn tokens() {
    let _guard = lockenv();
    let dir = tempdir().expect("tempdir");
    let codex = dir.path().join("codex.py");
    let agy = dir.path().join("agy.py");
    let grok = dir.path().join("grok.py");
    let csrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
def note(n):
    send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":n,"cachedInputTokens":1,"outputTokens":2,"reasoningOutputTokens":3,"totalTokens":n}}}})
def done(tid):
    send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
n=0
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        if n==1: note(10); note(25)
        else: note(55); done(tid)
    elif meth=="turn/steer":
        send({"jsonrpc":"2.0","id":rid,"result":{}}); note(40); done("t1")
"#;
    let csrc2 = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
n=0
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        if n==1:
            send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"other","tokenUsage":{"total":{"inputTokens":99,"totalTokens":99}}}})
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed","usage":{"inputTokens":7,"outputTokens":1,"totalTokens":8}}}})
        else:
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
"#;
    let asrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
n=0
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1}})
    elif meth in ("session/new","session/load"): send({"jsonrpc":"2.0","id":rid,"result":{"sessionId":"a1"}})
    elif meth=="session/set_model": send({"jsonrpc":"2.0","id":rid,"result":{}})
    elif meth=="session/prompt":
        n+=1
        send({"jsonrpc":"2.0","method":"session/update","params":{"sessionUpdate":"usage_update","used":9,"size":100}})
        if n==1: send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","usage":{"inputTokens":3,"cachedReadTokens":1,"outputTokens":4,"thoughtTokens":2,"totalTokens":10}}})
        else: send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
"#;
    let gsrc = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":rid,"result":{"sessionId":"g1"}})
    elif meth=="session/set_model": send({"jsonrpc":"2.0","id":rid,"result":{}})
    elif meth=="session/prompt": send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn","_meta":{"usage":{"input_tokens":5,"cached_tokens":1,"output_tokens":6,"reasoning_tokens":2,"total_tokens":14}}}})
"#;
    fs::write(&codex, csrc).expect("c");
    unsafe { std::env::set_var("HANLIN_MOCK_CODEX", &codex) };
    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("c");
    assert_eq!(
        sc.send("first").expect("s1"),
        hanlin::model::Delivery::Queued
    );
    assert_eq!(
        sc.send("steer").expect("s2"),
        hanlin::model::Delivery::Queued
    );
    assert!(matches!(next(&mut sc), Event::Started(_)));
    let ev = next(&mut sc);
    let done = match ev {
        Event::Accepted(_) => event(&mut sc),
        other => other,
    };
    assert_eq!(done, Event::Completed(Some(full())));
    assert_eq!(sc.send("two").expect("s3"), hanlin::model::Delivery::Queued);
    assert_eq!(event(&mut sc), Event::Completed(Some(later())));
    sc.shutdown();
    fs::write(&codex, csrc2).expect("c2");
    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("c2");
    assert_eq!(sc.send("one").expect("t1"), hanlin::model::Delivery::Queued);
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: Some(7),
            cached: None,
            output: Some(1),
            reasoning: None,
            written: None,
            total: Some(8)
        }))
    );
    assert_eq!(sc.send("two").expect("t2"), hanlin::model::Delivery::Queued);
    assert_eq!(event(&mut sc), Event::Completed(None));
    sc.shutdown();
    let csrc3 = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
n=0
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        turn={"id":tid,"status":"completed"}
        if n==1:
            send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":12,"totalTokens":12}}}})
        elif n==3:
            turn["usage"]={"totalTokens":3}
        elif n==4:
            send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":20,"totalTokens":20}}}})
        send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":turn}})
"#;
    fs::write(&codex, csrc3).expect("c3");
    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("c3");
    sc.send("one").expect("n1");
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: Some(12),
            cached: None,
            output: None,
            reasoning: None,
            written: None,
            total: Some(12)
        }))
    );
    sc.send("two").expect("n2");
    assert_eq!(event(&mut sc), Event::Completed(None));
    sc.send("three").expect("n3");
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: None,
            cached: None,
            output: None,
            reasoning: None,
            written: None,
            total: Some(3)
        }))
    );
    sc.send("four").expect("n4");
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: Some(8),
            cached: None,
            output: None,
            reasoning: None,
            written: None,
            total: Some(5)
        }))
    );
    sc.shutdown();
    let csrc4 = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
n=0; tid=None
for raw in sys.stdin:
    m=json.loads(raw); rid,meth=m.get("id"),m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":rid,"result":{"userAgent":"m"}})
    elif meth in ("thread/start","thread/resume"): send({"jsonrpc":"2.0","id":rid,"result":{"thread":{"id":"c1"}}})
    elif meth=="turn/start":
        n+=1; tid="t%d"%n
        send({"jsonrpc":"2.0","id":rid,"result":{"turn":{"id":tid}}})
        if n==1:
            send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":12,"totalTokens":12}}}})
        else:
            send({"jsonrpc":"2.0","method":"thread/tokenUsage/updated","params":{"threadId":"c1","tokenUsage":{"total":{"inputTokens":20,"totalTokens":20}}}})
            send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
    elif meth=="turn/steer":
        send({"jsonrpc":"2.0","method":"turn/completed","params":{"threadId":"c1","turn":{"id":tid,"status":"completed"}}})
        send({"jsonrpc":"2.0","id":rid,"error":{"code":-32000,"message":"steer rejected"}})
"#;
    fs::write(&codex, csrc4).expect("c4");
    let mut sc = Session::connect(boot(Vendor::Codex, "m2", Policy::Autonomous)).expect("c4");
    sc.send("one").expect("r1");
    assert_eq!(
        sc.send("steer").expect("r2"),
        hanlin::model::Delivery::Queued
    );
    assert_eq!(next(&mut sc), Event::Started("turn started".to_owned()));
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: Some(12),
            cached: None,
            output: None,
            reasoning: None,
            written: None,
            total: Some(12)
        }))
    );
    assert_eq!(next(&mut sc), Event::Started("turn started".to_owned()));
    assert_eq!(
        event(&mut sc),
        Event::Completed(Some(Usage {
            input: Some(8),
            cached: None,
            output: None,
            reasoning: None,
            written: None,
            total: Some(8)
        }))
    );
    sc.shutdown();
    fs::write(&agy, asrc).expect("a");
    fs::write(&grok, gsrc).expect("g");
    unsafe {
        std::env::set_var("HANLIN_MOCK_AGY", &agy);
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
    }
    let mut sa = Session::connect(boot(Vendor::Agy, "m1", Policy::Autonomous)).expect("a");
    sa.send("hi").expect("p1");
    assert_eq!(event(&mut sa), Event::Completed(Some(prompt())));
    sa.send("again").expect("p2");
    assert_eq!(event(&mut sa), Event::Completed(None));
    sa.shutdown();
    let mut sg = Session::connect(boot(Vendor::Grok, "m3", Policy::Autonomous)).expect("g");
    sg.send("hi").expect("g1");
    assert_eq!(event(&mut sg), Event::Completed(Some(meta())));
    sg.shutdown();
    unsafe {
        std::env::remove_var("HANLIN_MOCK_AGY");
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_MOCK_GROK");
    }
}
