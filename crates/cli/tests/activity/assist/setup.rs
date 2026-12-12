use super::{Order, Proc, fixture, scout, words};
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use tempfile::tempdir;

const CLEAN: &[&str] = &[
    "CODEX_THREAD_ID",
    "CODEX_SESSION_ID",
    "HANLIN_CODEX_NAMESPACE",
    "HANLIN_CODEX_ENDPOINT",
    "ANTIGRAVITY_CONVERSATION_ID",
    "HANLIN_CALLER",
    "CARGO_TERM_PROGRESS_WHEN",
    "CARGO_TERM_PROGRESS_WIDTH",
    "HANLIN_DEPTH",
    "HANLIN_SCOUT",
];

pub(super) struct Env {
    pub(super) home: PathBuf,
    pub(super) work: PathBuf,
    pub(super) mock: PathBuf,
    pub(super) events: PathBuf,
}

pub(super) fn hold() -> (Env, tempfile::TempDir) {
    let dir = tempdir().expect("temp");
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&work).expect("work");
    let mock = dir.path().join("codex.py");
    let events = dir.path().join("events");
    std::fs::write(&mock, fixture::CODEX).expect("mock");
    std::fs::create_dir_all(&events).expect("events");
    (
        Env {
            home,
            work,
            mock,
            events,
        },
        dir,
    )
}

impl Env {
    pub(super) fn command(&self, args: &[String], depth: Option<&str>) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hanlin"));
        for key in CLEAN {
            cmd.env_remove(key);
        }
        if let Some(depth) = depth {
            cmd.env("HANLIN_DEPTH", depth);
        }
        cmd.args(["--home", self.home.to_str().expect("utf8"), "--json"])
            .args(args)
            .env("HANLIN_MOCK_CODEX", &self.mock)
            .env("ASSIST_FIXTURE_EXE", env!("CARGO_BIN_EXE_hanlin"))
            .env("ASSIST_FIXTURE_HOME", &self.home)
            .env("ASSIST_FIXTURE_EVENTS", &self.events);
        cmd
    }

    pub(super) fn output(&self, args: &[String], depth: Option<&str>) -> Output {
        self.command(args, depth).output().expect("run")
    }

    pub(super) fn run(&self, args: &[String], depth: Option<&str>) -> Value {
        let out = self.output(args, depth);
        assert!(
            out.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&out.stderr),
            args.join(" ")
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    pub(super) fn deny(&self, args: &[String], depth: Option<&str>, message: &str) {
        let out = self.output(args, depth);
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && text.contains("policy:") && text.contains(message),
            "{text}"
        );
    }

    pub(super) fn prepare(&self, form: &str, tier: &str) -> u64 {
        self.formation(form, tier, "closed", "work")
    }

    pub(super) fn formation(&self, form: &str, tier: &str, entry: &str, summary: &str) -> u64 {
        for tier_name in ["heavy", "light", "standard", "leader"] {
            self.run(
                &words(&[
                    "template", "set", "--name", "solo", "--tier", tier_name, "--supply", "codex:m",
                ]),
                None,
            );
        }
        let mut seats = words(&[
            "formation",
            "create",
            "--id",
            form,
            "--goal",
            "ship",
            "--seat",
            "author:author",
            "--no-observer",
        ]);
        if entry == "resident" {
            seats.extend(words(&[
                "--seat",
                "verifier:verifier",
                "--seat",
                "research-a:researcher",
                "--seat",
                "research-b:researcher",
            ]));
        }
        self.run(&seats, None);
        let bound = self.run(
            &words(&[
                "seat",
                "bind",
                "--formation",
                form,
                "--seat",
                "author",
                "--worker",
                "author",
                "--template",
                "solo",
                "--tier",
                tier,
                "--entry",
                entry,
                "--cwd",
                self.work.to_str().unwrap(),
            ]),
            None,
        );
        self.run(
            &words(&[
                "obligation",
                "assign",
                "--formation",
                form,
                "--seat",
                "author",
                "--duty",
                "implement",
                "--summary",
                summary,
            ]),
            None,
        );
        bound["id"].as_u64().expect("binding")
    }

    pub(super) fn enable(&self, form: &str) {
        self.run(
            &words(&["formation", "assist", "--id", form, "--enable"]),
            None,
        );
    }

    pub(super) fn plant(&self, name: &str, body: &str) {
        std::fs::write(self.work.join(name), body).expect("plant");
    }

    pub(super) fn events(&self, event: &str) -> String {
        std::fs::read_to_string(self.events.join(event)).unwrap_or_default()
    }

    pub(super) fn signal(&self, event: &str) {
        std::fs::write(self.events.join(event), b"ready").expect("signal");
    }

    pub(super) fn daemon(&self, form: &str) -> Proc {
        let cwd = self.work.to_str().expect("utf8");
        let child = self
            .command(
                &words(&[
                    "serve",
                    "--formation",
                    form,
                    "--cwd",
                    cwd,
                    "--template",
                    "solo",
                    "--idle",
                    "15",
                ]),
                None,
            )
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("serve");
        Proc(Some(child))
    }

    pub(super) fn status(&self, form: &str) -> Value {
        self.run(&words(&["status", "--formation", form]), None)
    }

    pub(super) fn assist(&self, form: &str, parent: u64, seat: &str, summary: &str) -> Value {
        self.run(
            &scout(
                self,
                Order {
                    form,
                    parent,
                    seat,
                    summary,
                },
            ),
            Some("1"),
        )
    }

    pub(super) fn observations(&self, form: &str, seat: &str, delivery: &str) -> usize {
        self.book()["observations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| {
                item["formation"] == form && item["seat"] == seat && item["delivery"] == delivery
            })
            .count()
    }

    pub(super) fn obligation(&self, id: u64) -> Value {
        self.book()["obligations"][id.to_string()].clone()
    }

    pub(super) fn gone(&self, form: &str, seat: &str) -> bool {
        let view = self.run(&words(&["status", "--formation", form]), None);
        view["waiting"]
            .as_array()
            .expect("waiting")
            .iter()
            .all(|ob| ob["seat"] != seat)
    }

    pub(super) fn book(&self) -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(self.home.join("ledger.json")).expect("ledger"),
        )
        .expect("json")
    }
}
