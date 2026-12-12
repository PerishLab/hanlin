use super::{Env, pending};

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
        assert!(implementation.contains("- Current common decision: [[material:scope@4]]"));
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
            "scope@4",
        ]);
        self.signal("Implement-2.done");

        let review = self.prompt("Verify-3");
        assert!(review.contains(&format!(
            "- Declared submission basis for #{id}: [[material:scope@4]]"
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
            serde_json::json!(["scope@4"])
        );
        assert_eq!(read["continuation"], continuation["continuation"]);
        review
    }
}
