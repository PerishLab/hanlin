use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, sys
mode = os.environ.get("HANLIN_MOCK_MODE", "unsettled")
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "agy-sess-1"}})
    elif meth == "session/set_model": send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif meth == "session/prompt":
        if mode == "crashdiag":
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "halfway through build"}}}})
            sys.stderr.write("fatal: upstream reset\n"); sys.stderr.flush(); sys.exit(7)
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "stuck on missing token"}}}})
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "max_tokens"}})
"#;

const CODEX: &str = r#"import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}})
    elif meth in ("thread/start", "thread/resume"): send({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "codex-th-1"}}})
    elif meth == "turn/start":
        tid = f"turn-{rid}"; send({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": tid}}})
        send({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": {"threadId": "codex-th-1", "delta": "checking diff"}})
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": "codex-th-1", "turn": {"id": tid, "status": "failed", "error": {"message": "context overflow", "additionalDetails": "limit 128k"}}}})
"#;

const CALLER: &str = r#"import os, sys
open(os.environ["HANLIN_CALLER_LOG"], "a").write(sys.argv[3] + "\n" + sys.argv[4] + "\n")
"#;

struct Case<'a> {
    mode: &'a str,
    form: &'a str,
    supply: &'a str,
    delivery: &'a str,
    needles: &'a [&'a str],
}

struct Env {
    dir: TempDir,
    home: PathBuf,
    work: PathBuf,
    agy: PathBuf,
    codex: PathBuf,
    caller: PathBuf,
    log: PathBuf,
    mode: String,
}

impl Env {
    fn new(mode: &str) -> Self {
        let dir = tempdir().expect("tempdir");
        let (home, work) = (dir.path().join("state"), dir.path().join("work"));
        let agy = dir.path().join("agy.py");
        let codex = dir.path().join("codex.py");
        let caller = dir.path().join("caller.py");
        let log = dir.path().join("caller.log");
        fs::create_dir_all(&work).expect("work");
        fs::write(&agy, AGY).expect("agy");
        fs::write(&codex, CODEX).expect("codex");
        fs::write(&caller, CALLER).expect("caller");
        Self {
            dir,
            home,
            work,
            agy,
            codex,
            caller,
            log,
            mode: mode.to_owned(),
        }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        c.env_remove("HANLIN_DEPTH")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env("HANLIN_MOCK_AGY", &self.agy)
            .env("HANLIN_MOCK_CODEX", &self.codex)
            .env("HANLIN_MOCK_MODE", &self.mode)
            .arg("--home")
            .arg(&self.home)
            .arg("--json")
            .args(args);
        c
    }

    fn run(&self, args: &[&str]) -> Value {
        let out = self.cmd(args).output().expect("run");
        assert!(out.status.success(), "{}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ledger(home: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(home.join("ledger.json")).expect("read"))
        .expect("json")
}

#[test]
fn enriched() {
    let cases = [
        Case {
            mode: "unsettled",
            form: "f-unset",
            supply: "agy:gemini-4-carbon-low",
            delivery: "failed",
            needles: &[
                "turn ended without settling obligation",
                "stop=max_tokens",
                "session=agy:agy-sess-1",
                "last=\"stuck on missing token\"",
            ],
        },
        Case {
            mode: "crashdiag",
            form: "f-cdiag",
            supply: "agy:gemini-4-carbon-low",
            delivery: "unknown",
            needles: &[
                "agy acp closed while turn active",
                "exit=exit 7",
                "session=agy:agy-sess-1",
                "stderr=\"fatal: upstream reset\"",
                "last=\"halfway through build\"",
            ],
        },
        Case {
            mode: "codexfail",
            form: "f-cfail",
            supply: "codex:gpt-6.2-sol",
            delivery: "failed",
            needles: &[
                "turn failed: context overflow (limit 128k)",
                "stop=failed",
                "session=codex:codex-th-1",
                "last=\"checking diff\"",
            ],
        },
    ];
    for case in cases {
        let env = Env::new(case.mode);
        env.run(&["template", "set", "--name", "diag", "--supply", case.supply]);
        let cwd = env.work.to_str().expect("utf8");
        let out = env
            .cmd(&[
                "commission",
                "--tier",
                "standard",
                "--formation",
                case.form,
                "--goal",
                "g",
                "--cwd",
                cwd,
                "--template",
                "diag",
                "--summary",
                "work",
                "--idle",
                "5",
            ])
            .env("ANTIGRAVITY_CONVERSATION_ID", "conv-diag")
            .env("HANLIN_MOCK_CALLER", &env.caller)
            .env("HANLIN_CALLER_LOG", &env.log)
            .output()
            .expect("commission");
        assert!(out.status.success(), "{}", stderr(&out));
        let view = env.run(&[
            "wait",
            "--formation",
            case.form,
            "--settled",
            "--timeout",
            "10",
        ]);
        let u = view["unknowns"].as_array().expect("unknowns");
        let w = view["waiting"].as_array().expect("waiting");
        assert_eq!((u.len(), w.len()), (1, 1));
        assert_eq!(u[0]["delivery"], case.delivery);
        assert_eq!(view["seats"][0]["active"]["lifecycle"], "stale");
        let detail = u[0]["detail"].as_str().expect("detail");
        for needle in case.needles {
            assert!(
                detail.contains(needle),
                "{}: `{needle}` not in `{detail}`",
                case.mode
            );
        }
        let raw = ledger(&env.home);
        let hist = raw["formations"][case.form]["seats"]["author"]["history"]
            .as_array()
            .expect("history");
        assert_eq!(
            hist.len(),
            1,
            "{}: must fail closed without re-dispatch",
            case.mode
        );
        let start = Instant::now();
        while !env.log.exists() && start.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(50));
        }
        let notice = fs::read_to_string(&env.log).expect("caller attention notice");
        assert!(notice.contains("(attention)"), "{}: {notice}", case.mode);
        assert!(notice.contains("obligation #"), "{}: {notice}", case.mode);
        for needle in case.needles {
            assert!(
                notice.contains(needle),
                "{}: `{needle}` not in `{notice}`",
                case.mode
            );
        }
        let _ = &env.dir;
    }
}
