use hanlin::board::Task;
use hanlin::daemon::prompt::{Envelope, Origin, brief};
use hanlin::model::Duty;
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn verification() {
    let dir = tempdir().expect("tempdir");
    let exe = Path::new("/tmp/hanlin");
    let ob = Store::mutate(dir.path(), |s| {
        s.create(
            "f-p",
            "prompt check",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        s.assign(Task {
            formation: "f-p".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "verify delivery".to_owned(),
            post: None,
            artifact: Some("art:v1".to_owned()),
            against: None,
        })
    })
    .expect("assign");
    let ctx = Envelope {
        exe,
        home: dir.path(),
        formation: "f-p",
        seat: "verifier",
        binding: 42,
    };
    let origin = Origin {
        seat: "author",
        cwd: Some(Path::new("/tmp/repo")),
    };
    let text = brief(&ctx, &ob, Some(origin));
    assert!(text.contains(&format!(
        "Hanlin Obligation #{} assigned to seat `verifier` (binding `42`):",
        ob.id
    )));
    assert!(text.contains("- Duty: Verify"));
    assert!(text.contains("- Target artifact: art:v1"));
    assert!(text.contains("- Target cwd: /tmp/repo"));
    assert!(text.contains("- Task: verify delivery"));
    assert!(text.contains(&format!(
        "obligation judge --obligation {} --binding 42 --approved <true|false> --detail \"<findings>\" --repair author",
        ob.id
    )));
    assert!(text.contains("(When approving as verifier, omit `--repair author`.)"));
    assert!(!text.contains("Complete the work directly in the workspace."));
    assert!(!text.contains("git add"));
    assert!(text.contains("non-destructively without modifying tracked source files under review"));
    assert!(text.contains("git --no-optional-locks write-tree"));
    assert!(text.contains("unstaged == 0"));
    assert!(text.contains("untracked == 0"));
    assert!(text.contains("git diff --cached"));
    assert!(text.contains("Do not run `plumb guard`, full-workspace `--release` builds"));
    assert!(text.contains("SHA-256"));
    assert!(text.contains("mtime >="));
    assert!(text.contains("positive witness probe"));
    assert!(
        text.contains("stated task, acceptance criteria, claimed boundary, and repository gates")
    );
    assert!(text.contains("--approved false --repair author"));
    assert!(text.contains("out-of-scope enhancements"));
    assert!(text.contains("@coordinator"));
    assert!(text.contains("--mention coordinator"));
    assert!(text.contains("--approved true"));

    let mut implementation = ob;
    implementation.duty = Duty::Implement;
    let impltext = brief(&ctx, &implementation, None);
    for body in [&impltext, &{
        let mut repairob = implementation.clone();
        repairob.duty = Duty::Repair;
        brief(&ctx, &repairob, None)
    }] {
        assert!(body.contains("Complete the work directly in the workspace."));
        assert!(body.contains("2 consecutive attempts on the same compile/gate hypothesis"));
        assert!(
            body.contains("2 consecutive rounds rotating across different compiler/gate rules")
        );
        assert!(body.contains("minimal consumer before running throughput benchmarks"));
        assert!(body.contains("git add"));
        assert!(body.contains("before running final repository verification checks"));
        assert!(body.contains("staged and uncommitted when settling the obligation"));
        assert!(body.contains("git --no-optional-locks write-tree"));
        assert!(body.contains("do not run `plumb guard` unless the task explicitly asks for it"));
    }
}

#[test]
fn retrofit() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.create(
            "f-old",
            "legacy",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        Ok(())
    })
    .expect("create");
    let path = dir.path().join("ledger.json");
    let mut raw: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
    raw["formations"]["f-old"]
        .as_object_mut()
        .expect("obj")
        .remove("repairs");
    fs::write(&path, serde_json::to_string_pretty(&raw).expect("ser")).expect("write");
    let count = Store::query(dir.path(), |s| {
        Ok(s.ledger().formations.get("f-old").expect("form").repairs)
    })
    .expect("query");
    assert_eq!(count, 1);
}
