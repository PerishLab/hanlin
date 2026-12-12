use super::protocol::{AGENT, APP};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::{TempDir, tempdir};

pub(super) const AGY: &str = "agy:gemini-4-argon-medium";
pub(super) const CODEX: &str = "codex:gpt-6.2-sol";

pub(super) struct Sandbox {
    pub(super) root: TempDir,
}

pub(super) struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Sandbox {
    pub(super) fn new() -> Self {
        let root = tempdir().expect("sandbox");
        fs::write(root.path().join("agy.py"), AGENT).expect("agy mock");
        fs::write(root.path().join("codex.py"), APP).expect("codex mock");
        Self { root }
    }

    pub(super) fn command(&self, args: &str) -> Command {
        let path = self.root.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        command
            .env_remove("HANLIN_DEPTH")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID")
            .env("HOME", path)
            .env("HANLIN_MOCK_AGY", path.join("agy.py"))
            .env("HANLIN_MOCK_CODEX", path.join("codex.py"))
            .arg("--home")
            .arg(path.join("ledger"))
            .arg("--json")
            .args(args.split('|'));
        command
    }

    pub(super) fn ok(&self, args: &str) -> Value {
        let result = success(self.command(args).output().expect("hanlin"));
        if args.starts_with("commission|") {
            assert!(result["caller"].is_null());
            assert!(result["origin"].is_null());
        }
        result
    }

    pub(super) fn failure(&self, args: &str, reason: &str) {
        let out = self.command(args).output().expect("hanlin");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(reason),
            "{args}: {stderr}"
        );
    }

    pub(super) fn template(&self, name: &str, supply: &str) {
        self.ok(&format!("template|set|--name|{name}|--supply|{supply}"));
    }

    pub(super) fn mixed(&self, name: &str) {
        self.template(name, &format!("{AGY}|--supply|{CODEX}"));
    }

    pub(super) fn work(&self, name: &str, mode: &str) -> PathBuf {
        let cwd = self.root.path().join(name);
        fs::create_dir(&cwd).expect("work");
        fs::write(cwd.join("mode"), mode).expect("mode");
        fs::write(cwd.join("tracked.txt"), "baseline\n").expect("baseline");
        fs::write(
            cwd.join(".gitignore"),
            "agy.turns\ncodex.turns\nobserver.turns\ncomplete\n",
        )
        .expect("ignore");
        git(&cwd, &["init", "-q"]);
        git(&cwd, &["add", "."]);
        git(
            &cwd,
            &[
                "-c",
                "user.name=Mock",
                "-c",
                "user.email=mock@example.test",
                "commit",
                "-qm",
                "fixture",
            ],
        );
        cwd
    }

    pub(super) fn commission(&self, name: &str, template: &str, cwd: &Path) -> String {
        format!(
            "commission|--formation|{name}|--goal|goal|--cwd|{}|--template|{template}|--tier|standard|--summary|task|--no-serve|--no-observer|--no-origin|--caller|none",
            cwd.display()
        )
    }

    pub(super) fn daemon(&self, name: &str, template: &str, cwd: &Path) -> Daemon {
        let log =
            fs::File::create(self.root.path().join(format!("{name}.log"))).expect("daemon log");
        Daemon(
            self.command(&format!(
                "serve|--formation|{name}|--cwd|{}|--template|{template}|--tier|standard|--idle|10",
                cwd.display()
            ))
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("daemon"),
        )
    }

    pub(super) fn wait(&self, name: &str) -> Value {
        self.ok(&format!("wait|--formation|{name}|--settled|--timeout|10"))
    }

    pub(super) fn status(&self, name: &str) -> Value {
        self.ok(&format!("status|--formation|{name}"))
    }

    pub(super) fn bind(&self, name: &str, template: &str) -> String {
        format!(
            "seat|bind|--formation|{name}|--seat|author|--worker|worker-{name}|--template|{template}|--tier|standard"
        )
    }

    pub(super) fn book(&self) -> Value {
        serde_json::from_slice(
            &fs::read(self.root.path().join("ledger/ledger.json")).expect("ledger"),
        )
        .expect("json")
    }

    pub(super) fn due(&self) {
        let mut book = self.book();
        for quota in book["quotas"].as_object_mut().expect("quotas").values_mut() {
            quota["retry_at"] = Value::from(0);
        }
        fs::write(
            self.root.path().join("ledger/ledger.json"),
            serde_json::to_vec(&book).expect("json"),
        )
        .expect("due quota fixture");
    }
}

fn git(cwd: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(cwd)
            .args(args)
            .status()
            .expect("git")
            .success()
    );
}

fn success(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("json")
}

pub(super) fn until(mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "timed out waiting for isolated turn"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn kinds(view: &Value) -> Vec<&str> {
    view["supply_events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| event["kind"].as_str().expect("kind"))
        .collect()
}
