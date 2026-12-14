use super::super::{assign, candidate, spec, task};
use super::vendor::{FORM, Harness};
use hanlin::board::{Draft, Submit, Task};
use hanlin::engine::{Profile, Supply};
use hanlin::model::{Lifecycle, State, Tier, Vendor};
use hanlin::store::Store;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use tempfile::tempdir;

fn seed(repo: &Path) {
    fs::create_dir_all(repo).expect("mkdir repo");
    fs::write(repo.join("README.md"), "seed\n").expect("seed file");
    for args in [
        &["init"][..],
        &["config", "user.email", "test@example.com"][..],
        &["config", "user.name", "Test User"][..],
        &["add", "README.md"][..],
        &["commit", "-m", "initial"][..],
    ] {
        let ok = Command::new("git")
            .args(args)
            .current_dir(repo)
            .status()
            .expect("git")
            .success();
        assert!(ok, "git {args:?} failed");
    }
}

#[test]
fn pristine() {
    let dir = tempdir().expect("tempdir");
    let harness = Harness { dir: dir.path() };
    let repo = harness.dir.join("repo");
    seed(&repo);
    let (first, work) = Store::mutate(harness.dir, |s| {
        let mut tpl = spec();
        tpl.supply.push(candidate(Vendor::Codex, "gpt-mock"));
        tpl.supply.push(candidate(Vendor::Grok, "grok-mock"));
        s.define(tpl)?;
        s.create(
            FORM,
            "multi-seat authors",
            vec![
                ("author-a".to_owned(), "author".to_owned()),
                ("author-b".to_owned(), "author".to_owned()),
            ],
        )?;
        let mut req = assign(FORM);
        req.seat = "author-a".to_owned();
        req.worker = "wa".to_owned();
        req.cwd = Some(repo.clone());
        let bound = s.bind(req)?;
        let taska = s
            .assign(Task {
                seat: "author-a".to_owned(),
                ..task(FORM)
            })?
            .id;
        s.publish(Draft {
            formation: FORM.to_owned(),
            author: "author-a".to_owned(),
            binding: Some(bound.id),
            key: "a-update".to_owned(),
            body: "seat A finished work".to_owned(),
            mentions: vec![],
            reply: false,
        })?;
        s.submit(Submit {
            obligation: taska,
            binding: bound.id,
            artifact: "a-artifact".to_owned(),
            post: None,
        })?;
        let profile = Profile {
            formation: FORM,
            seat: "author-b",
            template: "core",
            tier: Some(Tier::Standard),
            cwd: &repo,
        };
        s.prefer(profile, Supply::Vendor(Vendor::Codex))?;
        let mut reqb = assign(FORM);
        reqb.seat = "author-b".to_owned();
        reqb.worker = "wb".to_owned();
        reqb.cwd = Some(repo.clone());
        let second = s.enlist(reqb, Some(Vendor::Codex))?;
        let taskb = s
            .assign(Task {
                seat: "author-b".to_owned(),
                ..task(FORM)
            })?
            .id;
        Ok((second.id, taskb))
    })
    .expect("setup");

    harness.mocked(|| {
        thread::scope(|scope| {
            let runner = scope.spawn(|| harness.run(&repo));
            let text = harness.prompt(&repo);
            Store::mutate(harness.dir, |s| {
                let bid = s.ledger().formations[FORM].seats["author-b"]
                    .current
                    .expect("backup");
                assert!(text.contains(&format!("--obligation {work} --binding {bid}")));
                s.submit(Submit {
                    obligation: work,
                    binding: bid,
                    artifact: "b-artifact".to_owned(),
                    post: None,
                })?;
                Ok(())
            })
            .expect("submit");
            fs::write(repo.join("done"), "").expect("release");
            assert!(runner.join().expect("runner").expect("serve"));
        });
    });

    let store = Store::read(harness.dir).expect("ledger");
    let ledger = store.ledger();
    assert!(ledger.formations[FORM].sequence > 0);
    let slot = &ledger.formations[FORM].seats["author-b"];
    assert_eq!(slot.history.len(), 2);
    assert_eq!(slot.history[0].id, first);
    assert_eq!(slot.history[0].lifecycle, Lifecycle::Revoked);
    assert_eq!(slot.history[1].lifecycle, Lifecycle::Active);
    assert_eq!(slot.history[1].snapshot.vendor, Vendor::Grok);
    assert_eq!(ledger.obligations[&work].state, State::Submitted);
}
