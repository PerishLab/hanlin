use hanlin::board::{Draft, Submit, Task};
use hanlin::daemon::lift;
use hanlin::daemon::prompt::{Envelope, Origin, brief};
use hanlin::engine::Request;
use hanlin::model::{Candidate, Duty, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn spec() -> Spec {
    Spec {
        name: "core".to_owned(),
        summary: "coding".to_owned(),
        tier: Some(Tier::Standard),
        supply: vec![cand(Vendor::Agy, "m1"), cand(Vendor::Codex, "m2")],
        charter: None,
        policy: Some(Policy::Autonomous),
    }
}

fn bindreq(form: &str, seat: &str, worker: &str) -> Request {
    Request {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "core".to_owned(),
        tier: None,
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn initrepo(cwd: &Path) -> (String, String) {
    git(cwd, &["init"]);
    git(cwd, &["config", "user.name", "Hanlin Test"]);
    git(cwd, &["config", "user.email", "hanlin@example.com"]);
    fs::write(cwd.join("tracked.txt"), "v1\n").expect("write tracked");
    fs::write(cwd.join("other.txt"), "keep\n").expect("write other");
    git(cwd, &["add", "tracked.txt", "other.txt"]);
    git(cwd, &["commit", "-m", "initial"]);
    let branch = git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let sha: String = git(cwd, &["rev-parse", "HEAD"]).chars().take(12).collect();
    (branch, sha)
}

#[test]
fn linkage() {
    let dir = tempdir().expect("tempdir");
    let vpost = Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f-link",
            "evidence linkage",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ab = s.bind(bindreq("f-link", "author", "w-a"))?;
        let _vb = s.bind(bindreq("f-link", "verifier", "w-v"))?;
        let earlier = s.publish(Draft {
            formation: "f-link".to_owned(),
            author: "author".to_owned(),
            binding: Some(ab.id),
            key: "pre".to_owned(),
            body: "before task".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        let ob = s.assign(Task {
            formation: "f-link".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "implement feature".to_owned(),
            post: Some(earlier.sequence),
            artifact: None,
            against: None,
        })?;
        let _mid = s.publish(Draft {
            formation: "f-link".to_owned(),
            author: "author".to_owned(),
            binding: Some(ab.id),
            key: "mid".to_owned(),
            body: "in progress".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        let latest = s.publish(Draft {
            formation: "f-link".to_owned(),
            author: "author".to_owned(),
            binding: Some(ab.id),
            key: "done".to_owned(),
            body: "ready for review".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        let _other = s.publish(Draft {
            formation: "f-link".to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "coord".to_owned(),
            body: "acknowledged".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        s.submit(Submit {
            obligation: ob.id,
            binding: ab.id,
            artifact: "art:done".to_owned(),
            post: None,
        })?;
        lift(s, "f-link").expect("lift");
        let verify = s
            .ledger()
            .obligations
            .values()
            .find(|item| item.duty == Duty::Verify && item.against == Some(ob.id))
            .expect("verify obligation");
        Ok((verify.post, latest.sequence))
    })
    .expect("mutate");
    assert_eq!(vpost.0, Some(vpost.1));
}

#[test]
fn fallback() {
    let dir = tempdir().expect("tempdir");
    let posts = Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f-fb",
            "evidence fallback",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
                ("second".to_owned(), "second".to_owned()),
                ("verifier-second".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ab = s.bind(bindreq("f-fb", "author", "w-a"))?;
        let sb = s.bind(bindreq("f-fb", "second", "w-s"))?;
        let _vb = s.bind(bindreq("f-fb", "verifier", "w-v"))?;
        let _vsb = s.bind(bindreq("f-fb", "verifier-second", "w-vs"))?;
        let prior = s.publish(Draft {
            formation: "f-fb".to_owned(),
            author: "author".to_owned(),
            binding: Some(ab.id),
            key: "prior".to_owned(),
            body: "old post".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        let first = s.assign(Task {
            formation: "f-fb".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "task with seed post".to_owned(),
            post: Some(prior.sequence),
            artifact: None,
            against: None,
        })?;
        let second = s.assign(Task {
            formation: "f-fb".to_owned(),
            seat: "second".to_owned(),
            duty: Duty::Implement,
            summary: "task without post".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: first.id,
            binding: ab.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        s.submit(Submit {
            obligation: second.id,
            binding: sb.id,
            artifact: "art:2".to_owned(),
            post: None,
        })?;
        lift(s, "f-fb").expect("lift");
        let v1 = s
            .ledger()
            .obligations
            .values()
            .find(|item| item.duty == Duty::Verify && item.against == Some(first.id))
            .expect("v1")
            .post;
        let v2 = s
            .ledger()
            .obligations
            .values()
            .find(|item| item.duty == Duty::Verify && item.against == Some(second.id))
            .expect("v2")
            .post;
        Ok((v1, prior.sequence, v2))
    })
    .expect("mutate");
    assert_eq!(posts.0, Some(posts.1));
    assert_eq!(posts.2, None);
}

#[test]
fn snapshot() {
    let home = tempdir().expect("home");
    let repo = tempdir().expect("repo");
    let plain = tempdir().expect("plain");
    let (branch, sha) = initrepo(repo.path());
    let ob = Store::mutate(home.path(), |s| {
        s.create(
            "f-git",
            "git snapshot",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.assign(Task {
            formation: "f-git".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "verify worktree".to_owned(),
            post: Some(7),
            artifact: Some("art:git".to_owned()),
            against: None,
        })
    })
    .expect("assign");
    let ctx = Envelope {
        exe: Path::new("/tmp/hanlin"),
        home: home.path(),
        formation: "f-git",
        seat: "verifier",
        binding: 9,
    };

    let clean = brief(
        &ctx,
        &ob,
        Some(Origin {
            seat: "author",
            cwd: Some(repo.path()),
        }),
    );
    assert!(clean.contains(&format!("- Target cwd: {}", repo.path().display())));
    assert!(clean.contains(&format!(
        "- Git snapshot: branch `{branch}`, HEAD `{sha}`, staged 0, unstaged 0, untracked 0"
    )));
    assert!(clean.contains("- Triggering post: #7"));
    assert!(!repo.path().join(".git/index.lock").exists());

    fs::write(repo.path().join("tracked.txt"), "v2\n").expect("edit tracked");
    fs::write(repo.path().join("added.txt"), "staged\n").expect("write added");
    git(repo.path(), &["add", "tracked.txt", "added.txt"]);
    fs::write(repo.path().join("other.txt"), "unstaged\n").expect("edit other");
    fs::write(repo.path().join("scratch.txt"), "untracked\n").expect("write untracked");

    let dirty = brief(
        &ctx,
        &ob,
        Some(Origin {
            seat: "author",
            cwd: Some(repo.path()),
        }),
    );
    assert!(dirty.contains(&format!(
        "- Git snapshot: branch `{branch}`, HEAD `{sha}`, staged 2, unstaged 1, untracked 1"
    )));
    assert!(!repo.path().join(".git/index.lock").exists());

    let nongit = brief(
        &ctx,
        &ob,
        Some(Origin {
            seat: "author",
            cwd: Some(plain.path()),
        }),
    );
    assert!(nongit.contains(&format!("- Target cwd: {}", plain.path().display())));
    assert!(!nongit.contains("- Git snapshot:"));
    assert!(nongit.contains("- Triggering post: #7"));
}
