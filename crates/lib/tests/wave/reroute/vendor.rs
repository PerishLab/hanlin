use super::super::{assign, candidate, spec, task};
use hanlin::board::{Review, Submit, Task};
use hanlin::daemon::{Config, serve};
use hanlin::engine::{Profile, Supply};
use hanlin::error::Outcome;
use hanlin::model::{Constraint, Delivery, Disposition, Duty, Lifecycle, State, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

pub(super) const FORM: &str = "vendor-233";

const LIMITED: &str = r#"import json, sys
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m.get("id"), m.get("method")
    if method == "initialize":
        send(id=rid, result={})
    elif method == "thread/start":
        send(id=rid, result={"thread": {"id": "primary"}})
    elif method == "turn/start":
        send(id=rid, result={"turn": {"id": "turn"}})
        send(method="turn/completed", params={"threadId": "primary", "turn": {
            "id": "turn", "status": "failed", "error": {"message": "quota exceeded"}}})
"#;

const BACKUP: &str = r#"import json, pathlib, sys, time
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m["id"], m["method"]
    if method == "initialize":
        send(id=rid, result={"protocolVersion": 1})
    elif method == "session/new":
        send(id=rid, result={"sessionId": "backup"})
    elif method == "session/set_model":
        send(id=rid, result={})
    elif method == "session/prompt":
        note = pathlib.Path("draft")
        note.write_text(m["params"]["prompt"][0]["text"], encoding="utf-8")
        note.rename("prompt")
        deadline = time.monotonic() + 5
        while not pathlib.Path("done").exists():
            assert time.monotonic() < deadline, "backup timed out"
            time.sleep(0.02)
        send(id=rid, result={"stopReason": "end_turn"})
"#;

pub(super) struct Harness<'a> {
    pub(super) dir: &'a Path,
}

impl Harness<'_> {
    pub(super) fn run(&self, cwd: &Path) -> Outcome<bool> {
        serve(Config {
            home: self.dir.to_path_buf(),
            formation: FORM.to_owned(),
            cwd: cwd.to_path_buf(),
            template: "core".to_owned(),
            tier: Tier::Standard,
            exe: "hanlin".into(),
            idle: 2,
        })
    }

    pub(super) fn mocked(&self, body: impl FnOnce()) {
        let mocks = [("HANLIN_MOCK_CODEX", LIMITED), ("HANLIN_MOCK_GROK", BACKUP)];
        let lock = super::ENV.lock().expect("env");
        for (key, source) in mocks {
            let path = self.dir.join(key);
            fs::write(&path, source).expect("mock");
            unsafe { std::env::set_var(key, path) };
        }
        body();
        for (key, _) in mocks {
            unsafe { std::env::remove_var(key) };
        }
        drop(lock);
    }

    pub(super) fn prompt(&self, cwd: &Path) -> String {
        let file = cwd.join("prompt");
        let limit = Instant::now() + Duration::from_secs(5);
        while !file.exists() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        fs::read_to_string(&file).expect("backup received prompt")
    }

    fn verifier(&self, supply: Supply<'_>, leader: bool, unhealthy: bool) -> (u64, u64) {
        let dir = self.dir;
        Store::mutate(dir, |s| {
            let mut tpl = spec();
            tpl.supply.push(candidate(Vendor::Codex, "gpt-mock"));
            tpl.supply.push(candidate(Vendor::Agy, "gemini-other"));
            let mut grok = candidate(Vendor::Grok, "grok-mock");
            grok.healthy = !unhealthy;
            tpl.supply.push(grok);
            s.define(tpl)?;
            if leader {
                s.define(Spec {
                    tier: Some(Tier::Leader),
                    supply: vec![candidate(Vendor::Grok, "grok-leader")],
                    ..spec()
                })?;
            }
            s.create(
                FORM,
                "verify failover",
                vec![
                    ("author".to_owned(), "author".to_owned()),
                    ("verifier".to_owned(), "verifier".to_owned()),
                ],
            )?;
            s.setdistinct(FORM, true)?;
            let author = s.bind(assign(FORM))?;
            let work = s.assign(task(FORM))?.id;
            s.submit(Submit {
                obligation: work,
                binding: author.id,
                artifact: "artifact".to_owned(),
                post: None,
            })?;
            let profile = Profile {
                formation: FORM,
                seat: "verifier",
                template: "core",
                tier: Some(Tier::Standard),
                cwd: dir,
            };
            s.prefer(profile, supply)?;
            let mut req = assign(FORM);
            req.seat = "verifier".to_owned();
            req.worker = "v1".to_owned();
            req.cwd = Some(dir.to_path_buf());
            let bound = match supply {
                Supply::Vendor(v) => s.enlist(req, Some(v))?,
                Supply::Pin(pin) => {
                    req.pin = Some(pin.clone());
                    s.bind(req)?
                }
                Supply::Any => s.bind(req)?,
            };
            let verify = s.assign(Task {
                seat: "verifier".to_owned(),
                duty: Duty::Verify,
                against: Some(work),
                ..task(FORM)
            })?;
            Ok((bound.id, verify.id))
        })
        .expect("setup")
    }
}

#[test]
fn soft() {
    let dir = tempdir().expect("tempdir");
    let harness = Harness { dir: dir.path() };
    let (first, oid) = harness.verifier(Supply::Vendor(Vendor::Codex), false, false);
    harness.mocked(|| {
        thread::scope(|scope| {
            let runner = scope.spawn(|| harness.run(harness.dir));
            let text = harness.prompt(harness.dir);
            Store::mutate(harness.dir, |s| {
                let bid = s.ledger().formations[FORM].seats["verifier"]
                    .current
                    .expect("backup");
                assert!(text.contains(&format!("--obligation {oid} --binding {bid}")));
                s.judge(Review {
                    obligation: oid,
                    binding: Some(bid),
                    approved: true,
                    detail: "backup approved".to_owned(),
                    repair: None,
                })?;
                Ok(())
            })
            .expect("judge");
            fs::write(harness.dir.join("done"), "").expect("release");
            assert!(runner.join().expect("runner").expect("serve"));
        });
    });
    let store = Store::read(harness.dir).expect("ledger");
    let ledger = store.ledger();
    let slot = &ledger.formations[FORM].seats["verifier"];
    assert_eq!(slot.history.len(), 2);
    assert_eq!(slot.vendor, None);
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Revoked);
    assert_eq!(
        slot.history[0].constraint,
        Some(Constraint::Vendor(Vendor::Codex))
    );
    assert_eq!(slot.history[1].lifecycle, Lifecycle::Active);
    assert_eq!(slot.history[1].snapshot.vendor, Vendor::Grok);
    assert_eq!(slot.history[1].snapshot.tier, Tier::Standard);
    assert_eq!(slot.history[1].constraint, None);
    let next = slot.history[1].id;
    let audited = ledger.supply.iter().any(|ev| {
        let matched = ev.kind == Disposition::Rerouted && ev.seat == "verifier";
        matched && ev.previous == Some(first) && ev.binding == next
    });
    assert!(audited);
    assert_eq!(ledger.obligations[&oid].state, State::Approved);
}

#[test]
fn pinned() {
    let dir = tempdir().expect("tempdir");
    let harness = Harness { dir: dir.path() };
    let pin = (Vendor::Codex, "gpt-mock".to_owned(), None);
    let (first, oid) = harness.verifier(Supply::Pin(&pin), false, false);
    harness.mocked(|| {
        assert!(harness.run(harness.dir).expect("serve"));
    });
    let store = Store::read(harness.dir).expect("ledger");
    let slot = &store.ledger().formations[FORM].seats["verifier"];
    assert_eq!(slot.history.len(), 1);
    assert_eq!(slot.history[0].id, first);
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Stale);
    assert_eq!(slot.pin, Some(pin));
    assert_eq!(store.ledger().obligations[&oid].state, State::Pending);
    let view = store.inspect(FORM).expect("inspect");
    assert_eq!(view.unknowns.len(), 1);
    assert_eq!(view.unknowns[0].delivery, Delivery::Limited);
}

#[test]
fn ceiling() {
    let dir = tempdir().expect("tempdir");
    let harness = Harness { dir: dir.path() };
    let (first, oid) = harness.verifier(Supply::Vendor(Vendor::Codex), true, true);
    harness.mocked(|| {
        assert!(harness.run(harness.dir).expect("serve"));
    });
    let store = Store::read(harness.dir).expect("ledger");
    let slot = &store.ledger().formations[FORM].seats["verifier"];
    assert_eq!(slot.history.len(), 1);
    assert_eq!(slot.history[0].id, first);
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Stale);
    assert!(!slot.history.iter().any(|b| b.snapshot.tier == Tier::Leader));
    assert_eq!(store.ledger().obligations[&oid].state, State::Pending);
    let view = store.inspect(FORM).expect("inspect");
    assert_eq!(view.unknowns.len(), 1);
    assert_eq!(view.unknowns[0].delivery, Delivery::Limited);
}
