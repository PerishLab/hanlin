mod env;
mod santi;

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

const AGY: &str = r#"import json, os, re, subprocess, sys, time
rec, rpccwd, modelid, vc = os.environ["HANLIN_TEST_REC"], None, None, 0
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def dump(n, d): p = os.path.join(rec, n); open(p + ".t", "w").write(json.dumps(d)); os.replace(p + ".t", p)
for raw in sys.stdin:
    m = json.loads(raw); rid, meth = m.get("id"), m.get("method")
    if meth == "initialize": send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}})
    elif meth in ("session/new", "session/load"): rpccwd = m["params"]["cwd"]; send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": f"agy-{os.getpid()}"}})
    elif meth == "session/set_model": modelid = m["params"]["modelId"]; send({"jsonrpc": "2.0", "id": rid, "result": {"modelId": modelid}})
    elif meth == "session/prompt":
        t = m["params"]["prompt"][0]["text"]
        seat = (re.search(r"assigned to seat `([^`]+)`", t) or [0, "unknown"])[1]
        jm = re.search(r"`([^`]+obligation judge[^`]+)`", t)
        if jm:
            vc += 1; dump(f"verify-{os.getpid()}-{vc}.json", {"proc": os.getcwd(), "rpccwd": rpccwd, "model": modelid, "prompt": t})
            cmd = re.sub(r" --repair \S+", "", jm.group(1).replace("<true|false>", "true").replace("<findings>", "ok"))
            subprocess.run(cmd, shell=True, check=True); send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}); continue
        cm = re.search(r"`([^`]+obligation submit[^`]+)`", t); assert cm, t
        dump(f"{seat}.json", {"proc": os.getcwd(), "rpccwd": rpccwd, "model": modelid, "prompt": t, "env": {"FOO": os.environ.get("FOO"), "BAZ": os.environ.get("BAZ"), "HANLIN_DEPTH": os.environ.get("HANLIN_DEPTH")}})
        if seat == "one":
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": m["params"]["sessionId"], "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "working"}}}})
            while not os.path.exists(os.path.join(rec, "gate.one")): time.sleep(0.02)
        subprocess.run(cm.group(1).replace("<concise-result-or-path>", f"art:{seat}").replace("<concise-answer>", f"ans:{seat}"), shell=True, check=True)
        send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}})
"#;

struct Env {
    dir: TempDir,
    form: String,
    worka: PathBuf,
    workb: PathBuf,
}

impl Env {
    fn new(form: &str) -> Self {
        let dir = tempdir().expect("tempdir");
        for d in ["work-A", "work-B", "rec"] {
            fs::create_dir_all(dir.path().join(d)).expect("mkdir");
        }
        fs::write(dir.path().join("agy.py"), AGY).expect("write agy");
        let worka = dir.path().join("work-A");
        let workb = dir.path().join("work-B");
        let env = Self {
            dir,
            form: form.to_owned(),
            worka,
            workb,
        };
        env.run("template|set|--name|alpha|--supply|agy:fixture-alpha");
        env.run("template|set|--name|beta|--supply|agy:fixture-beta");
        env
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn call(&self, dir: Option<&Path>, line: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        if let Some(d) = dir {
            cmd.current_dir(d);
        }
        cmd.env_remove("HANLIN_DEPTH")
            .env("HANLIN_MOCK_AGY", self.path("agy.py"))
            .env("HANLIN_TEST_REC", self.path("rec"))
            .arg("--home")
            .arg(self.path("state"))
            .arg("--json")
            .args(line.split('|'))
            .output()
            .expect("run hanlin")
    }

    fn run(&self, line: &str) -> Value {
        let out = self.call(None, line);
        assert!(out.status.success(), "stderr: {}", stderr(&out));
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn id(&self, line: &str) -> u64 {
        self.run(line)["id"].as_u64().expect("id")
    }

    fn ok(&self, dir: Option<&Path>, seat: &str, extra: &str) {
        let out = self.comm(dir, seat, extra);
        assert!(out.status.success(), "{}", stderr(&out));
    }

    fn comm(&self, dir: Option<&Path>, seat: &str, extra: &str) -> Output {
        let f = &self.form;
        self.call(dir, &format!("commission|--tier|standard|--formation|{f}|--goal|g|--seat|{seat}|--summary|{seat}|--idle|6|{extra}"))
    }

    fn start(&self, seat: &str, cwd: &Path, extra: &str) {
        self.ok(None, seat, &format!("--cwd|{}|{extra}", cwd.display()));
    }

    fn status(&self) -> Value {
        self.run(&format!("status|--formation|{}", self.form))
    }

    fn reviews(&self, n: usize) -> bool {
        self.status()["reviews"]
            .as_array()
            .is_some_and(|r| r.len() == n)
    }

    fn settle(&self) {
        fs::write(self.path("rec/gate.one"), "go").expect("gate");
        let done = self.run(&format!(
            "wait|--formation|{}|--settled|--timeout|15",
            self.form
        ));
        assert!(done["waiting"].as_array().expect("w").is_empty());
        assert!(done["unknowns"].as_array().expect("u").is_empty());
    }

    fn release(&self, seat: &str, bid: u64) {
        self.run(&format!(
            "seat|release|--formation|{}|--seat|{seat}|--binding|{bid}",
            self.form
        ));
    }

    fn deny(&self, cwd: &Path, tpl: &str) {
        let out = self.comm(
            None,
            "one",
            &format!("--cwd|{}|--template|{tpl}|--verify", cwd.display()),
        );
        assert!(
            !out.status.success() && stderr(&out).contains("conflict:"),
            "{}",
            stderr(&out)
        );
    }

    fn record(&self, name: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(self.path("rec").join(name)).expect("rec"))
            .expect("json")
    }

    #[rustfmt::skip]
    fn hascwd(&self, dir: &Path) -> bool {
        let needle = format!("- Target cwd: {}", dir.display());
        fs::read_dir(self.path("rec")).expect("rec").flatten().any(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("verify-") && self.record(&n)["prompt"].as_str().is_some_and(|p| p.contains(&needle))
        })
    }

    fn verify(&self, d1: &Path, d2: &Path) {
        until(|| {
            let v = self.status();
            self.path("rec/two.json").exists()
                && seat(&v, "two")["active"]["snapshot"]["confirmed"] == "fixture-beta"
        });
        let view = self.status();
        for (seat, dir, pair) in [
            ("one", d1, ("alpha", "fixture-alpha")),
            ("two", d2, ("beta", "fixture-beta")),
        ] {
            let raw = fs::canonicalize(dir).expect("canon");
            let w = raw.to_str().expect("utf8").trim_start_matches(r"\\?\");
            let want = Path::new(w);
            let rec = self.record(&format!("{seat}.json"));
            assert_eq!(Path::new(rec["proc"].as_str().expect("proc")), want);
            assert_eq!(
                (rec["rpccwd"].as_str(), rec["model"].as_str()),
                (Some(w), Some(pair.1))
            );
            let snap = &self::seat(&view, seat)["active"]["snapshot"];
            assert_eq!(snap["template"], pair.0);
            assert_eq!(snap["model"], pair.1);
            assert_eq!(snap["confirmed"], pair.1);
            assert_eq!(snap["cwd"], w);
        }
        self.settle();
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn until<F: FnMut() -> bool>(mut pred: F) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < Duration::from_secs(10), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
}

fn seat<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|s| s["seat"] == name)
        .expect("seat")
}

#[test]
fn pairing() {
    for (form, same) in [("f-diff", false), ("f-same", true)] {
        let env = Env::new(form);
        let dir = if same { &env.worka } else { &env.workb };
        env.start("one", &env.worka, "--template|alpha");
        until(|| env.path("rec/one.json").exists());
        env.start("two", dir, "--template|beta");
        env.verify(&env.worka, dir);
    }
}

#[test]
fn conflict() {
    let env = Env::new("f-lock");
    env.start("one", &env.worka, "--template|alpha");
    until(|| seat(&env.status(), "one")["active"]["activity"] == "running");
    let read = || {
        serde_json::from_str::<Value>(
            &fs::read_to_string(env.path("state/ledger.json")).expect("r"),
        )
        .expect("j")
    };
    let before = read();
    let miss = env.path("missing");
    env.deny(&env.workb, "alpha");
    env.deny(&env.worka, "beta");
    env.deny(&miss, "alpha");
    env.deny(&env.worka, "ghost");
    let after = read();
    assert_eq!(after["obligations"], before["obligations"]);
    assert_eq!(
        after["formations"]["f-lock"]["seats"],
        before["formations"]["f-lock"]["seats"]
    );
    env.settle();
}

#[test]
fn relcwd() {
    let env = Env::new("f-rel");
    let (d1, d2) = (env.path("c1"), env.path("c2"));
    let (s1, s2) = (d1.join("work-B"), d2.join("work-B"));
    fs::create_dir_all(&s1).expect("s1");
    fs::create_dir_all(&s2).expect("s2");
    env.ok(Some(&d1), "one", "--cwd|work-B|--template|alpha");
    until(|| env.path("rec/one.json").exists());
    env.ok(Some(&d2), "two", "--cwd|work-B|--template|beta");
    env.verify(&s1, &s2);
}

#[test]
fn replacement() {
    let env = Env::new("f-hist");
    let workc = env.path("work-C");
    fs::create_dir_all(&workc).expect("workc");
    env.start("one", &env.worka, "--template|alpha");
    until(|| env.path("rec/one.json").exists());
    env.start("two", &env.workb, "--template|beta");
    until(|| env.reviews(1) && seat(&env.status(), "two")["active"]["activity"] == "idle");
    let bid = seat(&env.status(), "two")["active"]["id"]
        .as_u64()
        .expect("bid");
    env.release("two", bid);
    env.start("two", &workc, "--template|beta|--verify");
    until(|| env.reviews(2));
    env.settle();
    for d in [&env.worka, &env.workb, &workc] {
        assert!(env.hascwd(d));
    }
}

#[test]
fn fallbackcwd() {
    let env = Env::new("f-fb");
    env.run("formation|create|--id|f-fb|--goal|fb|--seat|legacy:author|--seat|verifier:verifier");
    let b1 = env.id(
        "seat|bind|--tier|standard|--formation|f-fb|--seat|legacy|--worker|w1|--template|alpha|--entry|agy-acp",
    );
    let o1 =
        env.id("obligation|assign|--formation|f-fb|--seat|legacy|--duty|implement|--summary|old");
    env.run(&format!(
        "obligation|submit|--obligation|{o1}|--binding|{b1}|--artifact|art:old"
    ));
    env.release("legacy", b1);
    env.start("legacy", &env.workb, "--template|alpha|--verify");
    env.settle();
    assert!(env.hascwd(&env.workb));
}
