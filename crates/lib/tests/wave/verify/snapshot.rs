use super::*;
use hanlin::daemon::prompt::{Envelope, Origin, brief};

use std::{fs, path::Path, process::Command};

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

fn initrepo(cwd: &Path) -> (String, String, String) {
    git(cwd, &["init"]);
    git(cwd, &["config", "user.name", "Hanlin Test"]);
    git(cwd, &["config", "user.email", "hanlin@example.com"]);
    fs::write(cwd.join("tracked.txt"), "v1\n").expect("write tracked");
    fs::write(cwd.join("other.txt"), "keep\n").expect("write other");
    git(cwd, &["add", "tracked.txt", "other.txt"]);
    git(cwd, &["commit", "-m", "initial"]);
    let branch = git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let sha: String = git(cwd, &["rev-parse", "HEAD"]).chars().take(12).collect();
    let tree = git(cwd, &["--no-optional-locks", "write-tree"]);
    (branch, sha, tree)
}

#[test]
fn snapshot() {
    let home = tempdir().expect("home");
    let repo = tempdir().expect("repo");
    let plain = tempdir().expect("plain");
    let (branch, sha, tree) = initrepo(repo.path());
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
        "- Git snapshot: branch `{branch}`, HEAD `{sha}`, tree `{tree}`, staged 0, unstaged 0, untracked 0"
    )));
    assert!(clean.contains("- Triggering post: #7"));
    assert!(!repo.path().join(".git/index.lock").exists());

    fs::write(repo.path().join("tracked.txt"), "v2\n").expect("edit tracked");
    fs::write(repo.path().join("added.txt"), "staged\n").expect("write added");
    git(repo.path(), &["add", "tracked.txt", "added.txt"]);
    fs::write(repo.path().join("other.txt"), "unstaged\n").expect("edit other");
    fs::write(repo.path().join("scratch.txt"), "untracked\n").expect("write untracked");

    let next = git(repo.path(), &["--no-optional-locks", "write-tree"]);
    assert_ne!(next, tree);
    let dirty = brief(
        &ctx,
        &ob,
        Some(Origin {
            seat: "author",
            cwd: Some(repo.path()),
        }),
    );
    assert!(dirty.contains(&format!(
        "- Git snapshot: branch `{branch}`, HEAD `{sha}`, tree `{next}`, staged 2, unstaged 1, untracked 1"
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
