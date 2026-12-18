use super::super::{assign, candidate, spec, task};
use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::daemon::{Config, serve};
use hanlin::engine::Reassign;
use hanlin::model::{
    Blockage, Caller, Change, Constraint, Delivery, Duty, Lifecycle, Obligation, State, Tier,
    Vendor,
};
use hanlin::store::Store;
use hanlin::view::settled;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const FORM: &str = "policy-245";

const REFUSE: &str = r#"import json, pathlib, sys
count = pathlib.Path("codex-turns")
def send(**data): print(json.dumps(data), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    rid, method = m.get("id"), m.get("method")
    if method == "initialize":
        send(id=rid, result={})
    elif method == "thread/start":
        send(id=rid, result={"thread": {"id": "primary"}})
    elif method == "turn/start":
        n = int(count.read_text()) + 1 if count.exists() else 1
        count.write_text(str(n))
        send(id=rid, result={"turn": {"id": f"turn-{n}"}})
        send(method="turn/completed", params={"threadId": "primary", "turn": {
            "id": f"turn-{n}",
            "status": "failed",
            "error": {
                "code": "invalid_prompt",
                "message": "Invalid prompt: we've limited access to this content for safety reasons."
            }
        }})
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
        while not pathlib.Path("approved").exists():
            assert time.monotonic() < deadline, "backup timed out"
            time.sleep(0.02)
        send(id=rid, result={"stopReason": "end_turn"})
"#;

const CALLER: &str = r#"import pathlib, sys
with pathlib.Path(__file__).with_name("notice").open("a", encoding="utf-8") as out:
    print(sys.argv[3], sys.argv[4], file=out)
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
fn quarantine() {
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
            "verify policy refusal quarantine",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.setdistinct(FORM, true)?;
        s.attach(
            FORM,
            Some(Caller {
                vendor: Vendor::Agy,
                target: "upstream".to_owned(),
                cursor: 0,
                digest: None,
                error: None,
                instance: None,
                held: None,
                withheld: None,
            }),
            true,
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

    let codex = dir.path().join("codex.py");
    let grok = dir.path().join("grok.py");
    let caller = dir.path().join("caller.py");
    fs::write(&codex, REFUSE).expect("codex");
    fs::write(&grok, BACKUP).expect("grok");
    fs::write(&caller, CALLER).expect("caller");

    let lock = super::ENV.lock().expect("env");
    unsafe {
        std::env::set_var("HANLIN_MOCK_CODEX", &codex);
        std::env::set_var("HANLIN_MOCK_GROK", &grok);
        std::env::set_var("HANLIN_MOCK_CALLER", &caller);
    }

    assert!(run(dir.path(), &tree));

    assert_eq!(
        fs::read_to_string(tree.join("codex-turns"))
            .expect("codex count")
            .trim(),
        "1"
    );
    assert!(
        !tree.join("prompt").exists(),
        "backup vendor must not be auto-invoked on policy refusal"
    );

    let store = Store::read(dir.path()).expect("ledger");
    let slot = &store.ledger().formations[FORM].seats["verifier"];
    assert_eq!(slot.history.len(), 1);
    assert_eq!(slot.current, Some(first));
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Stale);

    let ob = &store.ledger().obligations[&oid];
    assert_eq!(ob.state, State::Blocked);
    let refusal = ob.refusal.as_ref().expect("structured policy_refusal");
    assert_eq!(refusal.classification, Blockage::Policy);
    assert_eq!(refusal.binding, first);
    assert_eq!(refusal.vendor, Some(Vendor::Codex));
    assert_eq!(refusal.code.as_deref(), Some("invalid_prompt"));
    assert_eq!(refusal.stage.as_deref(), Some("turn/completed"));
    let expected =
        format!("hanlin obligation reassign --obligation {oid} --binding {first} --vendor");
    assert!(
        ob.verdict
            .as_deref()
            .is_some_and(|text| text.contains(&expected)),
        "{:?}",
        ob.verdict
    );

    let view = store.inspect(FORM).expect("inspect");
    assert!(settled(&view), "wait --settled must return immediately");
    super::escalation::refusal(dir.path(), &view);
    assert_eq!(view.unknowns.len(), 1);
    assert_eq!(view.unknowns[0].delivery, Delivery::Policy);
    let progress = view
        .progress
        .iter()
        .find(|item| item.obligation == oid)
        .expect("progress");
    assert_eq!(progress.execution, Delivery::Policy);

    let report = store.usage(Some(FORM)).expect("usage");
    assert_eq!(report.stats.policy, 1);
    assert!(report.render().contains("policy=1"), "{}", report.render());

    let notice = fs::read_to_string(dir.path().join("notice")).expect("caller notice");
    assert!(notice.contains(&expected), "{notice}");
    assert!(!notice.contains("Mention `@verifier`"), "{notice}");

    let unread = Store::mutate(dir.path(), |s| s.inbox(FORM, "coordinator", false)).expect("inbox");
    assert!(
        unread
            .posts
            .iter()
            .any(|post| post.body.contains(&expected)),
        "{:?}",
        unread.posts
    );

    Store::mutate(dir.path(), |s| {
        s.publish(Draft {
            formation: FORM.to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "mention-does-not-unblock".to_owned(),
            body: "@verifier checking in".to_owned(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })
    })
    .expect("post");
    let after = Store::read(dir.path()).expect("read");
    assert_eq!(after.ledger().obligations[&oid].state, State::Blocked);
    assert!(after.ledger().obligations[&oid].refusal.is_some());

    let next = Store::mutate(dir.path(), |s| {
        let req = Reassign {
            obligation: oid,
            binding: first,
            supply: Constraint::Vendor(Vendor::Grok),
        };
        let plan = s.preview(&req)?;
        let receipt = s.reassign(&req, &plan.confirmation)?;
        assert_eq!(s.reassign(&req, &plan.confirmation)?, receipt);
        Ok(receipt.binding)
    })
    .expect("reassign to grok");

    let reassigned = Store::read(dir.path()).expect("read");
    let moved = &reassigned.ledger().obligations[&oid];
    assert_eq!(moved.state, State::Pending);
    assert!(moved.refusal.is_none());
    assert!(moved.verdict.is_none());
    let [_, block, resume] = reassigned.ledger().transitions.as_slice() else {
        panic!("expected one submission and one block/resume pair");
    };
    assert_eq!((block.obligation, resume.obligation), (oid, oid));
    assert_eq!((block.binding, resume.binding), (Some(first), Some(next)));
    assert_eq!(block.change, Change::Blocked);
    assert!(
        matches!(resume.change, Change::Resumed { block: Some(id), post: None } if id == block.id)
    );

    thread::scope(|scope| {
        let runner = scope.spawn(|| run(dir.path(), &tree));
        let prompt = tree.join("prompt");
        let limit = Instant::now() + Duration::from_secs(5);
        while !prompt.exists() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        let text = fs::read_to_string(&prompt).expect("backup received prompt");
        assert!(text.contains(&format!("--obligation {oid} --binding {next}")));
        Store::mutate(dir.path(), |s| {
            s.judge(Review {
                obligation: oid,
                binding: Some(next),
                approved: true,
                detail: "approved after vendor reassignment".to_owned(),
                repair: None,
            })?;
            Ok(())
        })
        .expect("judge");
        fs::write(tree.join("approved"), "").expect("release");
        assert!(runner.join().expect("runner"));
    });

    unsafe {
        std::env::remove_var("HANLIN_MOCK_CODEX");
        std::env::remove_var("HANLIN_MOCK_GROK");
        std::env::remove_var("HANLIN_MOCK_CALLER");
    }
    drop(lock);

    let done = Store::read(dir.path()).expect("final");
    assert_eq!(done.ledger().obligations[&oid].state, State::Approved);
    let slot = &done.ledger().formations[FORM].seats["verifier"];
    assert_eq!(slot.history.len(), 2);
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Revoked);
    assert_eq!(slot.history[1].id, next);
    assert_eq!(slot.history[1].snapshot.vendor, Vendor::Grok);
    assert!(
        done.ledger()
            .observations
            .iter()
            .any(|obs| obs.binding == first && obs.delivery == Delivery::Policy)
    );
}

#[test]
fn legacy() {
    let legacy = serde_json::json!({
        "id": 7,
        "formation": "old",
        "seat": "author",
        "duty": "implement",
        "state": "pending",
        "summary": "legacy work",
        "post": null,
        "artifact": null,
        "against": null,
        "author": null,
        "worker": null,
        "verdict": null
    });
    let ob: Obligation = serde_json::from_value(legacy).expect("legacy obligation");
    assert!(ob.refusal.is_none());
    let out = serde_json::to_value(&ob).expect("serialize");
    assert!(out.get("policy_refusal").is_none());
    assert_eq!(
        serde_json::to_value(Delivery::Policy).expect("delivery"),
        serde_json::json!("policy")
    );
    assert_eq!(
        serde_json::to_value(Blockage::Policy).expect("blockage"),
        serde_json::json!("policy_refusal")
    );
}
