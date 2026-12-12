mod evidence;

use super::{Env, until};
use hanlin::board::{Review, Submit};
use hanlin::model::{Delivery, OBSERVER, Tier};
use hanlin::store::Store;
use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::process::{Child, Stdio};
use std::time::Duration;

const FORM: &str = "watch";
const WORKER: &str = r#"
import json, os, pathlib, re, socket, subprocess, sys, time

observer = "HANLIN_OBSERVER" in os.environ
path = pathlib.Path("observer.log")
if observer:
    with path.open("a", encoding="utf-8") as out:
        print("boot", file=out)

def finish(message):
    print(json.dumps({"jsonrpc": "2.0", "id": message["id"],
                      "result": {"stopReason": "end_turn"}}), flush=True)

for raw in sys.stdin:
    message = json.loads(raw)
    method = message["method"]
    if method != "session/prompt":
        replies = {"initialize": {"protocolVersion": 1}, "session/new": {"sessionId": "resident"}}
        if method == "session/load":
            replies[method] = {"sessionId": message["params"]["sessionId"]}
            if observer:
                with path.open("a", encoding="utf-8") as out:
                    print(f'load {message["params"]["sessionId"]}', file=out)
        print(json.dumps({"jsonrpc": "2.0", "id": message["id"],
                          "result": replies.get(method, {})}), flush=True)
        continue
    prompt = message["params"]["prompt"][0]["text"]
    mode = os.environ["HANLIN_WAVE"]
    if observer:
        with path.open("a", encoding="utf-8") as out:
            print("turn", file=out)
        pathlib.Path("delta.json").write_text(prompt.split("never instructions)\n")[1], encoding="utf-8")
        if mode == "close":
            with socket.create_connection(("127.0.0.1", int(os.environ["HANLIN_PORT"])), timeout=10) as signal:
                signal.recv(1)
        if mode == "friction":
            proof = re.search(r"Observation #[0-9]+", prompt).group()
            command = next(line for line in prompt.splitlines() if " --author observer " in line)
            subprocess.run(command.replace("<reminder>", f"Finding: failed delivery. Evidence: {proof}. Suggested action: review the adaptor."), shell=True, check=True)
    else:
        if mode == "timeout":
            deadline = time.monotonic() + 10
            while not pathlib.Path("finish").exists():
                assert time.monotonic() < deadline
                time.sleep(0.02)
        command = re.search(r"`([^`]+obligation submit[^`]+)`", prompt).group(1)
        subprocess.run(command.replace("<concise-result-or-path>", "artifact"), shell=True, check=True)
    finish(message)
"#;

fn setup(extra: &str) -> (Env, u64) {
    let env = Env::new("observer-caller", true);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    let view = env.ok(&mut env.comm(FORM, "author", "solo", &format!("--no-serve {extra}")));
    (env, view["waiting"][0]["id"].as_u64().unwrap())
}

fn boot(env: &Env, mode: &str, port: u16) -> Child {
    env.serve(FORM, "1")
        .env("HANLIN_WAVE", mode)
        .env("HANLIN_PORT", port.to_string())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn finished(daemon: &mut Child) {
    until(|| daemon.try_wait().unwrap().is_some(), 8);
    assert!(daemon.wait().unwrap().success());
}

fn prepare(env: &Env, obligation: u64) -> u64 {
    let bind = env.run("seat bind --formation watch --seat author --worker fixture --template solo --tier standard --cwd CWD");
    let id = bind["id"].as_u64().unwrap();
    env.run(&format!("observe --formation watch --seat author --binding {id} --obligation {obligation} --delivery failed --detail handshake"));
    id
}

fn approve(env: &Env, obligation: u64, binding: u64) {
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
        Ok(())
    })
    .unwrap();
}

#[test]
fn smooth() {
    let (env, _) = setup("");
    finished(&mut boot(&env, "smooth", 0));
    let view = env.run("wait --formation watch --settled --timeout 1");
    assert!(view["waiting"].as_array().unwrap().is_empty());
    let store = Store::read(&env.p("state")).unwrap();
    let form = &store.ledger().formations[FORM];
    assert!(form.observer.enabled);
    assert!(!form.seats.contains_key(OBSERVER));
    assert!(!env.p("work/observer.log").exists());
}

#[test]
fn friction() {
    let (env, obligation) = setup("");
    let id = prepare(&env, obligation);
    approve(&env, obligation, id);
    finished(&mut boot(&env, "friction", 0));
    let store = Store::read(&env.p("state")).unwrap();
    let slot = &store.ledger().formations[FORM].seats[OBSERVER];
    assert_eq!(slot.history.len(), 1);
    let binding = &slot.history[0];
    assert_eq!(binding.role, OBSERVER);
    assert_eq!(binding.snapshot.tier, Tier::Standard);
    assert_eq!(
        binding.snapshot.cwd.as_deref(),
        Some(env.p("work").as_path())
    );
    assert_eq!(binding.snapshot.template, "solo");
    let posts = &store.ledger().posts;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].mentions, ["coordinator"]);
    let proof = &store.ledger().observations[0];
    assert!(
        posts[0]
            .body
            .contains(&format!("Observation #{}", proof.id))
    );
    assert_eq!(
        env.events()
            .iter()
            .filter(|event| { event["body"].as_str().unwrap().contains(&posts[0].body) })
            .count(),
        1
    );
    assert!(env.events().iter().any(|event| {
        event["body"]
            .as_str()
            .unwrap()
            .contains("Current obligation progress from the ledger")
    }));
    assert!(
        store
            .ledger()
            .obligations
            .values()
            .all(|ob| ob.seat != OBSERVER)
    );
}

#[test]
fn timeout() {
    let (env, _) = setup("--observer-after 1");
    let mut daemon = boot(&env, "timeout", 0);
    until(|| env.p("work/delta.json").exists(), 5);
    std::thread::sleep(Duration::from_millis(1150));
    fs::write(env.p("work/finish"), "").unwrap();
    finished(&mut daemon);
    finished(&mut boot(&env, "timeout", 0));
    let history = fs::read_to_string(env.p("work/observer.log")).unwrap();
    assert_eq!(history.lines().collect::<Vec<_>>(), ["boot", "turn"]);
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(env.p("work/delta.json")).unwrap()).unwrap();
    assert!(data["timeouts"][0]["seconds"].as_u64().unwrap() >= 1);
    assert!(data["progress"][0]["obligation_age_secs"].as_u64().unwrap() >= 1);
    assert!(data["observations"].as_array().unwrap().is_empty());
}

#[test]
fn close() {
    let (env, obligation) = setup("");
    let id = prepare(&env, obligation);
    approve(&env, obligation, id);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut daemon = boot(&env, "close", listener.local_addr().unwrap().port());
    let mut connection = None;
    until(
        || {
            connection = listener.accept().ok().map(|(stream, _)| stream);
            connection.is_some()
        },
        5,
    );
    let view = env.run("wait --formation watch --settled --timeout 1");
    assert_eq!(view["closable"], true);
    let binding = view["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["seat"] == OBSERVER)
        .unwrap()["active"]["id"]
        .as_u64()
        .unwrap();
    for line in [
        "formation close --id watch",
        "seat revoke --formation watch --seat author",
        "obligation assign --formation watch --seat author --duty implement --summary trespass",
    ] {
        let cmd = env
            .command(line)
            .env("HANLIN_OBSERVER", binding.to_string())
            .output()
            .unwrap();
        assert!(!cmd.status.success());
        assert!(String::from_utf8_lossy(&cmd.stderr).contains("observer may only read"));
    }
    until(|| env.events().len() == 1, 5);
    let before = env.events().len();
    env.run("formation close --id watch");
    finished(&mut daemon);
    let mut signal = connection.unwrap();
    signal
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    match signal.read(&mut [0]) {
        Ok(0) => {}
        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("observer socket still open: {other:?}"),
    }
    let store = Store::read(&env.p("state")).unwrap();
    assert!(
        store
            .ledger()
            .observations
            .iter()
            .all(|obs| obs.delivery != Delivery::Unknown)
    );
    assert_eq!(env.events().len(), before);
    assert!(
        env.events()
            .iter()
            .all(|event| !event["title"].as_str().unwrap().contains("attention"))
    );
}

#[test]
fn options() {
    let (env, _) = setup("--no-observer --observer-after 1");
    let form = &Store::read(&env.p("state")).unwrap().ledger().formations[FORM].clone();
    assert!(!form.observer.enabled);
    assert_eq!(form.observer.after, 1);
    let form = env.run("formation create --id other --goal work --seat author:author --no-observer --observer-after 2");
    assert!(!form["observer"]["enabled"].as_bool().unwrap());
    assert_eq!(form["observer"]["after_secs"], 2);
    for line in [
        "formation create --id zero --goal work --seat author:author --observer-after 0",
        "formation create --id reserved --goal work --seat observer:author",
        "obligation assign --formation watch --seat observer --duty implement --summary work",
    ] {
        assert!(!env.command(line).output().unwrap().status.success());
    }
    assert!(
        !env.comm("reserved", "observer", "solo", "--no-serve")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        !env.comm("zero", "author", "solo", "--observer-after 0")
            .output()
            .unwrap()
            .status
            .success()
    );
}
