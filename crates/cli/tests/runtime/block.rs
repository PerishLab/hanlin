use super::{Env, ledger, stderr};
use serde_json::Value;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

const WORKER: &str = r#"import json, os, pathlib, re, subprocess, sys, time
home = pathlib.Path(os.environ['HANLIN_TEST_HOME'])
mode = os.environ['HANLIN_MOCK_MODE']
pid = os.getpid()
turn = 0
def run(*args):
    cmd = [os.environ['HANLIN_TEST_CLI'], '--home', str(home), '--json', *args]
    return json.loads(subprocess.check_output(cmd, text=True))
def record(name, item):
    with (home / name).open('a', encoding='utf-8') as log:
        log.write(json.dumps(item) + '\n')
for raw in sys.stdin:
    message = json.loads(raw)
    method = message['method']
    result = {}
    if method == 'initialize':
        result = {'protocolVersion': 1}
    elif method in ('session/new', 'session/load'):
        record('sessions', pid)
        result = {'sessionId': f'agy-{pid}'}
    elif method == 'session/prompt':
        print(json.dumps({'jsonrpc': '2.0', 'method': 'session/update', 'params': {'sessionId': message['params']['sessionId'], 'update': {'sessionUpdate': 'agent_message_chunk', 'content': {'type': 'text', 'text': 'working'}}}}), flush=True)
        turn += 1
        text = message['params']['prompt'][0]['text']
        record('prompts', {'pid': pid, 'text': text})
        if turn == 1:
            obligation, binding = re.search(r'Obligation #(\d+).*binding `(\d+)`', text).groups()
            post = run('post', '--formation', 'hold', '--author', 'author', '--binding', binding,
                       '--key', 'question', '--mention', 'coordinator', '--body', 'Which scope?')
            if mode == 'pause':
                run('obligation', 'block', '--obligation', obligation, '--binding', binding,
                    '--reason', 'Need the scope decision', '--post', str(post['sequence']))
                gate = home / 'finish'
                deadline = time.monotonic() + 10
                while not gate.exists() and time.monotonic() < deadline:
                    time.sleep(0.02)
                assert gate.exists()
        else:
            run('obligation', 'submit', '--obligation', obligation, '--binding', binding,
                '--artifact', 'scope delivered')
        result = {'stopReason': 'end_turn'}
    print(json.dumps({'jsonrpc': '2.0', 'id': message['id'], 'result': result}), flush=True)
"#;

const CALLER: &str = r#"import sys
with open(sys.argv[2], 'a', encoding='utf-8') as log:
    log.write(sys.argv[3] + '\n' + sys.argv[4] + '\n')
"#;

fn setup(mode: &str) -> Env {
    let env = Env::new(mode);
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env
}

impl Env {
    fn start(&self) {
        let caller = self.dir.path().join("caller.py");
        let target = format!("agy:{}", self.home.join("callbacks").display());
        fs::write(&self.agy, WORKER).expect("mock worker");
        fs::write(&caller, CALLER).expect("mock caller");
        let out = self.cmd("commission|--formation|hold|--goal|ship|--cwd|CWD|--template|solo|--tier|standard|--summary|scope|--idle|1|--no-origin")
        .args(["--caller", &target])
        .env("HANLIN_MOCK_CALLER", &caller)
        .env("HANLIN_TEST_CLI", env!("CARGO_BIN_EXE_hanlin"))
        .env("HANLIN_TEST_HOME", &self.home)
        .output()
        .expect("commission");
        assert!(out.status.success(), "{}", stderr(&out));
    }

    fn records(&self, name: &str) -> Vec<Value> {
        fs::read_to_string(self.home.join(name))
            .expect("mock log")
            .lines()
            .map(|line| serde_json::from_str(line).expect("record"))
            .collect()
    }

    fn attention(&self) {
        let start = Instant::now();
        let path = self.home.join("callbacks");
        loop {
            let text = fs::read_to_string(&path).unwrap_or_default();
            if text.contains("Hanlin · hold · attention")
                && text.contains("Need the scope decision")
            {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "callbacks: {text}"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn close(&self, view: &Value) {
        let id = view["awaiting"][0].as_u64().expect("awaiting approval");
        self.run(&format!(
            "obligation|judge|--obligation|{id}|--approved|true|--detail|done"
        ));
        self.run("formation|close|--id|hold");
    }
}

#[test]
fn warmth() {
    let env = setup("pause");
    env.start();
    env.attention();
    let status = env.run("status|--formation|hold");
    let active = &status["seats"][0]["active"];
    assert_eq!(active["activity"], "running");
    assert_eq!(status["blocked"][0]["state"], "blocked");
    assert_eq!(status["blocked"][0]["post"], 1);
    assert_eq!(status["blocked"][0]["verdict"], "Need the scope decision");
    let event = &status["escalations"][0];
    assert!(event["waiting_seconds"].is_number());
    assert!(event["acknowledged_at"].is_null());
    let command = format!(
        "obligation|acknowledge|--obligation|{}|--block|{}",
        event["obligation"], event["block"]
    );
    let nested = env
        .cmd(&command)
        .env("HANLIN_DEPTH", "1")
        .output()
        .expect("nested");
    assert!(!nested.status.success());
    let receipt = env.run(&command);
    assert!(receipt["acknowledged_at"].is_number());
    assert_eq!(
        receipt["acknowledged_at"],
        env.run(&command)["acknowledged_at"]
    );
    assert_eq!(status["closable"], false);
    let out = env
        .cmd("formation|close|--id|hold")
        .output()
        .expect("close");
    assert!(!out.status.success());
    fs::write(env.home.join("finish"), "").expect("finish turn");

    let view = env.wait("hold", "8");
    assert_eq!(view["blocked"], status["blocked"]);
    assert_eq!(view["unknowns"], serde_json::json!([]));
    assert_eq!(view["seats"][0]["active"]["activity"], "idle");
    thread::sleep(Duration::from_millis(1300));
    assert_eq!(env.records("prompts").len(), 1);
    let binding = active["id"].as_u64().expect("binding");
    env.run(&format!("post|--formation|hold|--author|author|--binding|{binding}|--key|note|--mention|author|--body|Still waiting"));
    assert_eq!(env.wait("hold", "0")["blocked"], view["blocked"]);

    env.run("post|--formation|hold|--author|coordinator|--key|answer|--mention|author|--body|Use the original scope");
    let view = env.wait("hold", "8");
    let review = &view["reviews"][0];
    assert_eq!(review["state"], "submitted");
    assert_eq!(review["id"], status["blocked"][0]["id"]);
    assert_eq!(review["author"], active["id"]);
    assert_eq!(review["artifact"], "scope delivered");
    assert_eq!(view["seats"][0]["active"]["session"], active["session"]);
    let prompts = env.records("prompts");
    let sessions = env.records("sessions");
    assert_eq!((prompts.len(), sessions.len()), (2, 1));
    assert_eq!(prompts[0]["pid"], sessions[0]);
    assert_eq!(prompts[1]["pid"], sessions[0]);
    assert!(
        prompts[1]["text"]
            .as_str()
            .expect("text")
            .contains("Use the original scope")
    );
    env.close(&view);
}

#[test]
fn handoff() {
    let env = setup("pause");
    env.start();
    env.attention();
    env.run("post|--formation|hold|--author|coordinator|--key|answer|--mention|author|--body|Use the original scope");
    fs::write(env.home.join("finish"), "").expect("finish turn");
    let view = env.wait("hold", "8");
    assert_eq!(view["reviews"][0]["artifact"], "scope delivered");
    let prompts = env.records("prompts");
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0]["pid"], prompts[1]["pid"]);
    assert!(
        prompts[1]["text"]
            .as_str()
            .expect("text")
            .contains("Use the original scope")
    );
    env.close(&view);
}

#[test]
fn obsolete() {
    let env = setup("unused");
    env.run("formation|create|--id|hold|--goal|ship|--seat|author:author");
    let bind = "seat|bind|--formation|hold|--seat|author|--template|solo|--tier|standard|--worker";
    let old = env.run(&format!("{bind}|old"))["id"]
        .as_u64()
        .expect("binding");
    env.run(&format!(
        "seat|release|--formation|hold|--seat|author|--binding|{old}"
    ));
    let current = env.run(&format!("{bind}|new"))["id"]
        .as_u64()
        .expect("binding");
    assert_ne!(old, current);
    let id =
        env.run("obligation|assign|--formation|hold|--seat|author|--duty|implement|--summary|work")
            ["id"]
            .as_u64()
            .expect("obligation");
    let command = "obligation|block|--obligation";
    let out = env
        .cmd(&format!("{command}|{id}|--binding|{old}|--reason|old"))
        .output()
        .expect("block");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("stale or inactive binding"));
    let view = env.run("status|--formation|hold");
    assert_eq!(view["waiting"][0]["id"], id);
    assert_eq!(view["blocked"], serde_json::json!([]));
    let saved = env.run(&format!(
        "{command}|{id}|--binding|{current}|--reason|need help"
    ));
    assert_eq!(saved["state"], "blocked");
}

#[test]
fn reminder() {
    let env = setup("appeal");
    env.start();
    let view = env.wait("hold", "8");
    let book = ledger(&env.home);
    let observations = book["observations"].as_array().expect("observations");
    assert_eq!(
        observations
            .iter()
            .filter(|ob| ob["detail"] == "reminder")
            .count(),
        1
    );
    let prompts = env.records("prompts");
    let text = prompts[1]["text"].as_str().expect("reminder");
    let id = view["reviews"][0]["id"].as_u64().expect("obligation");
    let binding = view["seats"][0]["active"]["id"].as_u64().expect("binding");
    assert!(text.contains("after your @coordinator post"));
    assert!(text.contains(&format!(
        "obligation block --obligation {id} --binding {binding} --reason \"<summary>\""
    )));
    assert!(text.contains("If your work is complete") && text.contains("obligation submit"));
    env.close(&view);
}
