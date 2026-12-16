use super::super::{assign, candidate, spec, task};
use hanlin::board::{Review, Submit, Task};
use hanlin::daemon::{Config, serve};
use hanlin::model::{Delivery, Duty, Lifecycle, State, Tier, Vendor};
use hanlin::store::Store;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const FORM: &str = "policy-stale-245";

const DELAYED: &str = r#"import json, pathlib, sys, time
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m.get("id"), m.get("method")
    if method == "initialize":
        send(id=rid, result={})
    elif method == "thread/start":
        send(id=rid, result={"thread": {"id": "stale-primary"}})
    elif method == "turn/start":
        send(id=rid, result={"turn": {"id": "turn-1"}})
        pathlib.Path("started").write_text("1", encoding="utf-8")
        deadline = time.monotonic() + 5
        while not pathlib.Path("release").exists():
            assert time.monotonic() < deadline, "stale codex timed out"
            time.sleep(0.02)
        send(method="turn/completed", params={"threadId": "stale-primary", "turn": {
            "id": "turn-1",
            "status": "failed",
            "error": {
                "code": "invalid_prompt",
                "message": "Invalid prompt: we've limited access to this content for safety reasons."
            }
        }})
"#;

const NEXT: &str = r#"import json, pathlib, sys, time
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m["id"], m["method"]
    if method == "initialize":
        send(id=rid, result={"protocolVersion": 1})
    elif method == "session/new":
        send(id=rid, result={"sessionId": "replacement"})
    elif method == "session/set_model":
        send(id=rid, result={})
    elif method == "session/prompt":
        note = pathlib.Path("draft")
        note.write_text(m["params"]["prompt"][0]["text"], encoding="utf-8")
        note.rename("prompt")
        deadline = time.monotonic() + 5
        while not pathlib.Path("approved").exists():
            assert time.monotonic() < deadline, "replacement timed out"
            time.sleep(0.02)
        send(id=rid, result={"stopReason": "end_turn"})
"#;

fn run(home: &Path, work: &Path) -> bool {
    serve(Config {
        home: home.to_path_buf(),
        formation: FORM.to_owned(),
        cwd: work.to_path_buf(),
        template: "core".to_owned(),
        tier: Tier::Standard,
        exe: "hanlin".into(),
        idle: 2,
    })
    .expect("serve")
}

#[test]
fn late() {
    let dir = tempdir().expect("tempdir");
    let tree = dir.path().join("work");
    fs::create_dir_all(&tree).expect("tree");
    let (first, oid) = Store::mutate(dir.path(), |s| {
        let mut tpl = spec();
        tpl.supply.push(candidate(Vendor::Codex, "gpt-mock"));
        tpl.supply.push(candidate(Vendor::Grok, "grok-mock"));
        s.define(tpl)?;
        s.create(
            FORM,
            "stale binding late policy refusal must not block replacement",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let author = s.bind(assign(FORM))?;
        let work = s.assign(task(FORM))?.id;
        s.submit(Submit {
            obligation: work,
            binding: author.id,
            artifact: "artifact".to_owned(),
            post: None,
        })?;
        let mut req = assign(FORM);
        req.seat = "verifier".to_owned();
        req.worker = "v1".to_owned();
        req.cwd = Some(tree.clone());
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
    .expect("setup");

    let codex = dir.path().join("codex-stale.py");
    let grok = dir.path().join("grok-next.py");
    fs::write(&codex, DELAYED).expect("codex");
    fs::write(&grok, NEXT).expect("grok");

    let lock = super::ENV.lock().expect("env");
    unsafe {
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
    }

    let mut second = 0;
    thread::scope(|scope| {
        let runner = scope.spawn(|| run(dir.path(), &tree));
        let started = tree.join("started");
        let limit = Instant::now() + Duration::from_secs(5);
        while !started.exists() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(started.exists(), "initial binding never started");

        second = Store::mutate(dir.path(), |s| {
            let revoked = s.revoke(FORM, "verifier")?;
            assert_eq!(revoked.map(|b| b.id), Some(first));
            let mut req = assign(FORM);
            req.seat = "verifier".to_owned();
            req.worker = "v2".to_owned();
            req.pin = Some((Vendor::Grok, "grok-mock".to_owned(), None));
            req.cwd = Some(tree.clone());
            Ok(s.bind(req)?.id)
        })
        .expect("revoke and bind replacement");

        fs::write(tree.join("release"), "").expect("release late refusal");

        let prompt = tree.join("prompt");
        let limit = Instant::now() + Duration::from_secs(5);
        while !prompt.exists() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        let text = fs::read_to_string(&prompt).expect("replacement received prompt");
        assert!(text.contains(&format!("--obligation {oid} --binding {second}")));

        let mid = Store::read(dir.path()).expect("mid ledger");
        let ob = &mid.ledger().obligations[&oid];
        assert_eq!(ob.state, State::Pending);
        assert!(ob.refusal.is_none());
        let slot = &mid.ledger().formations[FORM].seats["verifier"];
        assert_eq!(slot.current, Some(second));
        assert_eq!(slot.history[0].lifecycle, Lifecycle::Revoked);

        Store::mutate(dir.path(), |s| {
            s.judge(Review {
                obligation: oid,
                binding: Some(second),
                approved: true,
                detail: "approved by replacement binding".to_owned(),
                repair: None,
            })?;
            Ok(())
        })
        .expect("judge");
        fs::write(tree.join("approved"), "").expect("finish");
        assert!(runner.join().expect("runner"));
    });

    unsafe {
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_MOCK_GROK");
    }
    drop(lock);

    let done = Store::read(dir.path()).expect("final ledger");
    let ob = &done.ledger().obligations[&oid];
    assert_eq!(ob.state, State::Approved);
    assert!(ob.refusal.is_none());
    assert!(done.ledger().observations.iter().any(|obs| {
        obs.formation == FORM && obs.binding == first && obs.delivery == Delivery::Policy
    }));
    assert!(
        !done
            .ledger()
            .posts
            .iter()
            .any(|post| post.formation == FORM && post.body.contains("obligation reassign")),
        "stale late refusal must not emit reassignment notice"
    );
}
