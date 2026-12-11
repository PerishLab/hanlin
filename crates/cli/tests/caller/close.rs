use super::{Env, until};
use hanlin::board::{Draft, Review, Submit};
use hanlin::model::Delivery;
use hanlin::store::Store;
use std::io::Read;
use std::net::TcpListener;
use std::process::Stdio;
use std::time::Duration;

const WORKER: &str = r#"import json, os, socket, sys, time
from pathlib import Path

for raw in sys.stdin:
    message = json.loads(raw)
    method = message["method"]
    if method == "session/prompt":
        with socket.create_connection(("127.0.0.1", int(os.environ["HANLIN_CLOSE_PORT"])), timeout=15) as signal:
            if os.environ["HANLIN_CLOSE_PIPE"] == "1":
                closed = Path(os.environ["HANLIN_CLOSE_FLAG"])
                while not closed.exists():
                    time.sleep(0.01)
                os.close(sys.stdout.fileno())
            signal.recv(1)
        break
    results = {"initialize": {"protocolVersion": 1}, "session/new": {"sessionId": "resident"}}
    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": results.get(method, {})}), flush=True)
"#;

fn close(env: &Env, obligation: u64, binding: u64) -> u64 {
    Store::mutate(&env.p("state"), |s| {
        s.submit(Submit {
            obligation,
            binding,
            artifact: "result".into(),
            post: None,
        })?;
        s.judge(Review {
            obligation,
            binding: None,
            approved: true,
            detail: "accepted".into(),
            repair: None,
        })?;
        s.publish(Draft {
            formation: "f-close".into(),
            author: "author".into(),
            binding: Some(binding),
            key: "final".into(),
            body: "final update".into(),
            mentions: vec!["coordinator".into()],
            reply: false,
        })?;
        s.close("f-close")?;
        Ok(s.ledger().revision + 1)
    })
    .unwrap()
}

fn shutdown(pipe: &str) {
    let env = Env::new("conv-close", true);
    std::fs::write(env.p("agy.py"), WORKER).unwrap();
    let view = env.ok(&mut env.comm("f-close", "author", "solo", "--no-serve"));
    let obligation = view["waiting"][0]["id"].as_u64().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut daemon = env
        .serve("f-close", "60")
        .env(
            "HANLIN_CLOSE_PORT",
            listener.local_addr().unwrap().port().to_string(),
        )
        .env("HANLIN_CLOSE_PIPE", pipe)
        .env("HANLIN_CLOSE_FLAG", env.p("closed.flag"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut signal = None;
    until(
        || {
            signal = listener.accept().ok().map(|(stream, _)| stream);
            signal.is_some()
        },
        5,
    );
    let mut signal = signal.unwrap();
    let mut binding = None;
    until(
        || {
            let store = Store::read(&env.p("state")).unwrap();
            binding = store.ledger().observations.iter().find_map(|item| {
                (item.obligation == Some(obligation) && item.delivery == Delivery::Started)
                    .then_some(item.binding)
            });
            binding.is_some()
        },
        5,
    );
    let revision = close(&env, obligation, binding.unwrap());
    std::fs::write(env.p("closed.flag"), "closed").unwrap();

    let mut exit = None;
    until(
        || {
            exit = daemon.try_wait().unwrap();
            exit.is_some()
        },
        5,
    );
    assert!(exit.unwrap().success());
    signal
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    match signal.read(&mut [0]) {
        Ok(0) => {}
        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("worker socket still open: {other:?}"),
    }
    assert_eq!(
        Store::read(&env.p("state")).unwrap().ledger().revision,
        revision,
        "ledger changed after close"
    );
    assert!(
        !env.p("attempts.log").exists(),
        "callback attempted after close"
    );
}

#[test]
fn resident() {
    shutdown("0");
}

#[test]
fn disconnect() {
    shutdown("1");
}
