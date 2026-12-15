use super::*;
use crate::model::State;

#[test]
fn delayed() {
    let ctx = Envelope {
        exe: Path::new("hanlin"),
        home: Path::new("fixture"),
        formation: "wave",
        seat: "author",
        binding: 42,
    };
    let post = Post {
        id: 2,
        formation: "wave".to_owned(),
        sequence: 2,
        reference: "#2".to_owned(),
        binding: None,
        key: "b2".to_owned(),
        author: "coordinator".to_owned(),
        mentions: vec!["author".to_owned()],
        body: "Use B2".to_owned(),
        reply: false,
        review: None,
    };
    let text = nudge(&ctx, &post, None);
    assert!(!text.contains("Live"), "{text}");
    assert!(text.contains("#2") && text.contains("Use B2"), "{text}");
    assert!(
        text.contains("material decision show --formation wave"),
        "{text}"
    );
}

fn item(id: u64, duty: Duty) -> Obligation {
    Obligation {
        id,
        formation: "wave".to_owned(),
        seat: "verifier".to_owned(),
        duty,
        state: State::Pending,
        summary: "review".to_owned(),
        post: None,
        artifact: Some("artifact".to_owned()),
        against: Some(1),
        verification: None,
        investigation: None,
        continuation: None,
        author: None,
        worker: None,
        verdict: None,
        rejection: None,
        prior: None,
        resume: None,
        timing: None,
        created: None,
        dispatcher: None,
        judged: None,
        blocks: Default::default(),
        relief: None,
        basis: None,
        attempts: Vec::new(),
    }
}

#[test]
fn verify() {
    let ctx = Envelope {
        exe: Path::new("hanlin"),
        home: Path::new("fixture"),
        formation: "wave",
        seat: "verifier",
        binding: 42,
    };
    let ob = item(9, Duty::Verify);
    let plain = reminder(&ctx, &ob, false, Some("hl-237"));
    assert!(
        plain.starts_with("Obligation #9 is still pending"),
        "{plain}"
    );
    assert!(
        plain.contains(
            "hanlin --home fixture --json obligation judge --obligation 9 --binding 42 --approved true --detail \"<summary>\""
        ),
        "{plain}"
    );
    assert!(
        plain.contains(
            "hanlin --home fixture --json obligation judge --obligation 9 --binding 42 --approved false --detail \"<findings>\" --repair hl-237"
        ),
        "{plain}"
    );
    assert!(
        plain.contains(
            "hanlin --home fixture --json obligation block --obligation 9 --binding 42 --reason \"<summary>\""
        ),
        "{plain}"
    );
    assert!(
        plain.contains("Plain text replies and board posts (`post`) do not settle this obligation"),
        "{plain}"
    );
    assert!(plain.contains("do not rerun full checks"), "{plain}");

    let asked = reminder(&ctx, &ob, true, None);
    assert!(
        asked.starts_with("Obligation #9 is still pending after your @coordinator post."),
        "{asked}"
    );
    assert!(asked.contains("If your work is complete"), "{asked}");
    assert!(asked.contains("--repair author"), "{asked}");
    assert!(
        asked.contains(
            "hanlin --home fixture --json obligation block --obligation 9 --binding 42 --reason \"<summary>\""
        ),
        "{asked}"
    );
    assert!(asked.contains("do not rerun full checks"), "{asked}");
}
