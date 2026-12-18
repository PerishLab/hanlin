mod escalation;
mod policy;
mod revoked;
mod sibling;
mod vendor;
use super::{assign, candidate, spec, task};
use hanlin::board::{Review, Submit, Task};
use hanlin::daemon::{Config, serve};
use hanlin::error::Outcome;
use hanlin::model::{Caller, Delivery, Duty, Lifecycle, State, Tier, Vendor};
use hanlin::store::Store;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

pub(super) static ENV: Mutex<()> = Mutex::new(());
const FORM: &str = "failover";

const CODEX: &str = r#"import json, pathlib, sys
fault = pathlib.Path("fault").read_text()
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m.get("id"), m.get("method")
    if method == "initialize":
        send(id=rid, result={})
    elif method == "thread/start":
        if fault == "auth":
            send(id=rid, error={"message": "unauthorized"})
        else:
            send(id=rid, result={"thread": {"id": "primary"}})
    elif method == "turn/start":
        if fault == "failed":
            send(id=rid, error={"message": "runtime broke"})
        else:
            send(id=rid, result={"turn": {"id": "turn"}})
            send(method="turn/completed", params={"threadId": "primary", "turn": {
                "id": "turn", "status": "failed", "error": {"message": "quota exceeded"}}})
"#;

const GROK: &str = r#"import json, pathlib, sys, time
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
        if pathlib.Path("twice").exists():
            send(id=rid, error={"code": -32001, "message": "backup broke"})
            continue
        note = pathlib.Path("draft")
        note.write_text(m["params"]["prompt"][0]["text"], encoding="utf-8")
        note.rename("prompt")
        deadline = time.monotonic() + 5
        while not pathlib.Path("approved").exists():
            assert time.monotonic() < deadline, "verification timed out"
            time.sleep(0.02)
        send(id=rid, result={"stopReason": "end_turn"})
"#;

const CALLER: &str = r#"import pathlib, sys
with pathlib.Path(__file__).with_name("notice").open("a", encoding="utf-8") as out:
    print(sys.argv[3], sys.argv[4], file=out)
"#;

#[derive(Clone, Copy)]
enum Ending {
    Approved,
    Twice,
    Exhausted,
    Author,
}

struct Fixture<'a> {
    dir: &'a Path,
    end: Ending,
}

impl Fixture<'_> {
    fn setup(&self) -> Outcome<(u64, u64)> {
        let end = self.end;
        let mut template = spec();
        let codex = candidate(Vendor::Codex, "gpt-mock");
        if matches!(end, Ending::Author) {
            template.supply.insert(0, codex);
        } else {
            template.supply.push(codex);
        }
        match end {
            Ending::Exhausted => {
                template.supply.push(candidate(Vendor::Agy, "gemini-other"));
                template.supply.push(candidate(Vendor::Agy, "gpt-other"));
                let mut unhealthy = candidate(Vendor::Grok, "grok-mock");
                unhealthy.healthy = false;
                template.supply.push(unhealthy);
            }
            _ => template.supply.push(candidate(Vendor::Grok, "grok-mock")),
        }
        if matches!(end, Ending::Twice) {
            template.supply.push(candidate(Vendor::Agy, "claude-mock"));
        }
        Store::mutate(self.dir, |s| {
            s.define(template)?;
            let mut seats = vec![("author".to_owned(), "author".to_owned())];
            if !matches!(end, Ending::Author) {
                seats.push(("verifier".to_owned(), "verifier".to_owned()));
            }
            s.create(FORM, "verify the artifact", seats)?;
            s.setdistinct(FORM, true)?;
            s.attach(FORM, Some(Self::caller()), true)?;
            let author = s.bind(assign(FORM))?;
            let work = s.assign(task(FORM))?.id;
            if matches!(end, Ending::Author) {
                return Ok((author.id, work));
            }
            s.submit(Submit {
                obligation: work,
                binding: author.id,
                artifact: "artifact".to_owned(),
                post: None,
            })?;
            let mut req = assign(FORM);
            req.seat = "verifier".to_owned();
            req.worker = "initial-verifier".to_owned();
            req.cwd = Some(self.dir.to_path_buf());
            let verifier = s.bind(req)?;
            assert_eq!(verifier.snapshot.vendor, Vendor::Codex);
            let verify = s.assign(Task {
                seat: "verifier".to_owned(),
                duty: Duty::Verify,
                against: Some(work),
                ..task(FORM)
            })?;
            Ok((verifier.id, verify.id))
        })
    }

    fn caller() -> Caller {
        Caller {
            vendor: Vendor::Agy,
            target: "upstream".to_owned(),
            cursor: 0,
            digest: None,
            error: None,
            instance: None,
            held: None,
            withheld: None,
        }
    }

    fn approve(&self, oid: u64) -> Outcome<()> {
        let dir = self.dir;
        let prompt = dir.join("prompt");
        let limit = Instant::now() + Duration::from_secs(5);
        while !prompt.exists() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        Store::mutate(self.dir, |s| {
            let bid = s.ledger().formations[FORM].seats["verifier"]
                .current
                .expect("backup");
            let text =
                fs::read_to_string(&prompt).expect("backup received the verification prompt");
            assert!(text.contains(&format!("--obligation {oid} --binding {bid}")));
            s.judge(Review {
                obligation: oid,
                binding: Some(bid),
                approved: true,
                detail: "backup approved".to_owned(),
                repair: None,
            })?;
            Ok(())
        })?;
        fs::write(dir.join("approved"), "").expect("release mock prompt");
        Ok(())
    }

    fn run(&self) -> Outcome<bool> {
        let dir = self.dir;
        serve(Config {
            home: dir.to_path_buf(),
            formation: FORM.to_owned(),
            cwd: dir.to_path_buf(),
            template: "core".to_owned(),
            tier: Tier::Standard,
            exe: "hanlin".into(),
            idle: 2,
        })
    }
}

fn scenario(fault: (&str, Delivery), end: Ending) {
    let dir = tempdir().expect("tempdir");
    let dir = dir.path();
    let fixture = Fixture { dir, end };
    let (first, oid) = fixture.setup().expect("setup");
    fs::write(dir.join("fault"), fault.0).expect("fault");
    if matches!(end, Ending::Twice) {
        fs::write(dir.join("twice"), "").expect("twice");
    }
    let mocks = [
        ("HANLIN_MOCK_CODEX", CODEX),
        ("HANLIN_MOCK_GROK", GROK),
        ("HANLIN_MOCK_CALLER", CALLER),
    ];
    let lock = ENV.lock().expect("env");
    for (key, source) in mocks {
        let path = dir.join(key);
        fs::write(&path, source).expect("mock");
        unsafe { std::env::set_var(key, path) };
    }
    thread::scope(|scope| {
        let runner = scope.spawn(|| fixture.run());
        if matches!(end, Ending::Approved) {
            fixture.approve(oid).expect("judge");
        }
        assert!(runner.join().expect("runner").expect("serve"));
    });
    if matches!(end, Ending::Twice) {
        assert!(fixture.run().expect("serve again"));
    }
    for (key, _) in mocks {
        unsafe { std::env::remove_var(key) };
    }
    drop(lock);
    fixture.evidence((first, oid), fault.1);
}

impl Fixture<'_> {
    fn evidence(&self, ids: (u64, u64), delivery: Delivery) {
        let (dir, end) = (self.dir, self.end);
        let (first, oid) = ids;
        let store = Store::read(dir).expect("ledger");
        let ledger = store.ledger();
        let form = &ledger.formations[FORM];
        let seat = if matches!(end, Ending::Author) {
            "author"
        } else {
            "verifier"
        };
        let slot = &form.seats[seat];
        let original = &slot.history[0];
        let latest = slot.history.last().expect("binding");
        assert_eq!(slot.current, Some(latest.id));
        assert_eq!(original.id, first);
        assert!(ledger.observations.iter().any(|o| {
            o.binding == first && o.obligation == Some(oid) && o.delivery == delivery
        }));
        if matches!(end, Ending::Approved | Ending::Twice) {
            assert_eq!(slot.history.len(), 2);
            assert_eq!(original.lifecycle, Lifecycle::Revoked);
            assert_eq!(latest.snapshot.vendor, Vendor::Grok);
        } else {
            assert_eq!(slot.history.len(), 1);
        }
        let view = store.inspect(FORM).expect("status");
        let notice = fs::read_to_string(dir.join("notice")).expect("caller notified");
        let verdict = &ledger.obligations[&oid];
        if matches!(end, Ending::Approved) {
            assert_eq!(latest.lifecycle, Lifecycle::Active);
            assert_eq!(verdict.state, State::Approved);
            assert_eq!(verdict.verdict.as_deref(), Some("backup approved"));
            assert!(view.unknowns.is_empty());
            assert!(notice.contains("· settled"));
            assert!(!notice.contains("· attention"));
        } else {
            assert_eq!(latest.lifecycle, Lifecycle::Stale);
            assert_eq!(verdict.state, State::Pending);
            assert_eq!(view.unknowns.len(), 1);
            assert_eq!(view.unknowns[0].binding, latest.id);
            assert_eq!(view.unknowns[0].obligation, Some(oid));
            assert_eq!(notice.matches("· attention").count(), 1);
            assert!(notice.contains(&format!("binding {}", latest.id)));
        }
        if matches!(end, Ending::Twice) {
            assert_eq!(view.unknowns[0].delivery, Delivery::Failed);
        }
    }
}

#[test]
fn replacement() {
    for fault in [
        ("limited", Delivery::Limited),
        ("auth", Delivery::Auth),
        ("failed", Delivery::Failed),
    ] {
        scenario(fault, Ending::Approved);
    }
}

#[test]
fn bounded() {
    scenario(("limited", Delivery::Limited), Ending::Twice);
}

#[test]
fn exhausted() {
    scenario(("limited", Delivery::Limited), Ending::Exhausted);
}

#[test]
fn author() {
    scenario(("limited", Delivery::Limited), Ending::Author);
}
