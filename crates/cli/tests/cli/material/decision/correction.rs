use super::{Env, pending};
use serde_json::Value;

impl Env {
    pub(super) fn correct(&self, predecessor: &str, author: &str, reviewer: &str) -> String {
        let continuation = self.run(&[
            "obligation",
            "assign",
            "--formation",
            "wave",
            "--seat",
            "author",
            "--duty",
            "implement",
            "--summary",
            "Correct settled delivery",
            "--continues",
            predecessor,
            "--reason",
            "New evidence",
        ]);
        assert_eq!(
            continuation["continuation"]["predecessor"].to_string(),
            predecessor
        );
        let implementation = self.prompt("Implement-2");
        assert!(implementation.contains("- Current common decision: [[material:scope@5]]"));
        let id = continuation["id"].to_string();
        self.run(&[
            "obligation",
            "submit",
            "--obligation",
            &id,
            "--binding",
            author,
            "--artifact",
            "tree-v3",
            "--basis",
            "scope@5",
        ]);
        self.signal("Implement-2.done");

        let review = self.prompt("Verify-3");
        assert!(review.contains(&format!(
            "- Declared submission basis for #{id}: [[material:scope@5]]"
        )));
        assert!(review.contains("- Target artifact: tree-v3"));
        let status = self.status();
        let verify = pending(&status, "verify");
        assert_eq!(verify["against"], continuation["id"]);
        self.run(&[
            "obligation",
            "judge",
            "--obligation",
            &verify["id"].to_string(),
            "--binding",
            reviewer,
            "--approved",
            "true",
            "--detail",
            "Correction verified",
        ]);
        self.signal("Verify-3.done");
        let read = self.run(&["obligation", "read", "--obligation", &id]);
        assert_eq!(read["state"], "approved");
        assert_eq!(
            read["decision_basis"]["declared"],
            serde_json::json!(["scope@5"])
        );
        assert_eq!(read["continuation"], continuation["continuation"]);
        review
    }

    pub(super) fn approve(&self, id: &str, reviewer: &str) -> Value {
        let read = ["obligation", "read", "--obligation", id];
        let context = self.run(&read);
        assert_eq!(
            context["decision_context"]["current"]["reference"],
            "scope@5"
        );
        assert_eq!(
            context["decision_context"]["review_dispatch"]["reference"],
            "scope@4"
        );
        let approved = self.run(&[
            "obligation",
            "judge",
            "--obligation",
            id,
            "--binding",
            reviewer,
            "--approved",
            "true",
            "--detail",
            "checked",
        ]);
        assert_eq!(
            approved["decision_basis"]["approval"]["current"]["reference"],
            "scope@5"
        );
        assert_eq!(
            approved["decision_basis"]["approval"]["changed_since_dispatch"],
            true
        );
        assert_eq!(
            approved["decision_basis"]["approval"]["changed_since_submission"],
            true
        );
        assert!(approved["decision_basis"]["approval"]["declared_matches_current"].is_null());
        assert_eq!(
            self.run(&read)["decision_basis"],
            approved["decision_basis"]
        );
        approved
    }

    pub(super) fn history(&self, id: &str, approved: &Value) {
        let before = self.ledger();
        let read = self.run(&["obligation", "read", "--obligation", id]);
        assert_eq!(read["decision_basis"], approved["decision_basis"]);
        assert!(self.ledger() == before, "history read wrote the ledger");
    }
}

#[test]
fn approval() {
    let env = Env::new();
    let author = env.prepare();
    let delivery = env.run(&[
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "author",
        "--duty",
        "implement",
        "--summary",
        "Produce the reviewed artifact",
    ])["id"]
        .to_string();
    let mut daemon = env.daemon();
    let evidence = std::panic::catch_unwind(|| env.inspect(&author, &delivery));
    if evidence.is_err() {
        let _ = daemon.kill();
    }
    let status = daemon.wait().expect("mock daemon exit");
    if let Err(error) = evidence {
        std::panic::resume_unwind(error);
    }
    assert!(status.success());
}

impl Env {
    fn inspect(&self, author: &str, delivery: &str) {
        assert!(self.prompt("Implement").contains("[[material:scope@1]]"));
        let artifact = self.root.path().join("artifact");
        let original = super::super::read(self, "wave", "scope@1");
        std::fs::write(&artifact, original["body"].as_str().expect("material body"))
            .expect("first write");
        let first = std::fs::read_to_string(&artifact).expect("first artifact");
        self.revise("1", "MATERIAL TWO");
        assert!(
            self.prompt("Implement.notice")
                .contains("[[material:scope@2]]")
        );
        let submit = self.run(&[
            "obligation",
            "submit",
            "--obligation",
            delivery,
            "--binding",
            author,
            "--artifact",
            &first,
            "--basis",
            "scope@1",
        ]);
        assert_eq!(submit["decision_basis"]["declared"][0], "scope@1");
        assert_eq!(submit["decision_basis"]["current_at_submission"], "scope@2");
        self.signal("Implement.done");
        self.signal("verify-ready");

        let review = self.prompt("Verify");
        assert!(review.contains("- Current common decision: [[material:scope@2]]"));
        assert!(review.contains("- Target artifact: MATERIAL ONE"));
        let status = self.status();
        let id = pending(&status, "verify")["id"].to_string();
        let reviewer = super::binding(&status, "verifier");
        self.revise("2", "MATERIAL THREE");
        let notice = self.prompt("Verify.notice");
        assert!(notice.contains("[[material:scope@2]]") && notice.contains("[[material:scope@3]]"));
        let pending = self.run(&["obligation", "read", "--obligation", &id]);
        assert_eq!(
            pending["decision_context"]["review_dispatch"]["reference"],
            "scope@2"
        );
        assert_eq!(
            pending["decision_context"]["current"]["reference"],
            "scope@3"
        );
        let inspected = std::fs::read_to_string(&artifact).expect("artifact at approval");
        let approved = self.run(&[
            "obligation",
            "judge",
            "--obligation",
            &id,
            "--binding",
            &reviewer,
            "--approved",
            "true",
            "--detail",
            &format!("Inspected {inspected}"),
        ]);
        self.signal("Verify.done");
        self.revise("3", "MATERIAL FOUR");
        std::fs::write(&artifact, "MATERIAL FOUR").expect("correct later artifact");
        assert_eq!(
            std::fs::read_to_string(&artifact).expect("final artifact"),
            "MATERIAL FOUR"
        );
        assert_eq!(first, "MATERIAL ONE");
        assert_eq!(submit["artifact"], "MATERIAL ONE");
        assert_eq!(approved["artifact"], "MATERIAL ONE");
        assert_eq!(approved["verdict"], "Inspected MATERIAL ONE");
        let basis = &approved["decision_basis"];
        assert_eq!(basis["declared"][0], "scope@1");
        assert_eq!(basis["current_at_submission"], "scope@2");
        assert_eq!(basis["approval"]["current"]["reference"], "scope@3");
        assert_eq!(basis["approval"]["declared_matches_current"], false);
        self.run(&["formation", "close", "--id", "wave"]);
        self.history(&id, &approved);
    }
}
