use hanlin::board::Task;
use hanlin::daemon::prompt::{Context, Origin, brief};
use hanlin::model::Duty;
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn verifyprompt() {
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
    let ctx = Context {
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
    assert!(
        text.contains("stated task, acceptance criteria, claimed boundary, and repository gates")
    );
    assert!(text.contains("--approved false --repair author"));
    assert!(text.contains("out-of-scope enhancements"));
    assert!(text.contains("@coordinator"));
    assert!(text.contains("--approved true"));

    let mut implob = ob;
    implob.duty = Duty::Implement;
    let impltext = brief(&ctx, &implob, None);
    assert!(impltext.contains("Complete the work directly in the workspace."));
    assert!(impltext.contains("git add"));
    assert!(impltext.contains("before running final repository verification checks"));
    assert!(impltext.contains("staged and uncommitted when settling the obligation"));

    let mut repairob = implob;
    repairob.duty = Duty::Repair;
    let repairtext = brief(&ctx, &repairob, None);
    assert!(repairtext.contains("Complete the work directly in the workspace."));
    assert!(repairtext.contains("git add"));
    assert!(repairtext.contains("before running final repository verification checks"));
    assert!(repairtext.contains("staged and uncommitted when settling the obligation"));
}

#[test]
fn legacyledger() {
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
    assert_eq!(count, 3);
}
