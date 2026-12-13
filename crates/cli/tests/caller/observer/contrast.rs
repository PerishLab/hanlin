use super::{Env, STATUS, closed, fixture, setup};
use hanlin::model::{Delivery, Observation, Usage};
use hanlin::store::Store;
use serde_json::Value;
use std::fs;

#[test]
fn metrics() {
    for measured in [true, false] {
        let env = Env::new("observer-contrast", true);
        fs::write(env.p("agy.py"), fixture::WORKER).unwrap();
        env.run("formation create --id watch --goal deliver --observer-after 1 --seat author:author --seat verifier:verifier");
        let author = env.bind();
        env.run("template set --name review --supply codex:gpt-6.2-sol");
        let verifier = env.run("seat bind --formation watch --seat verifier --worker reviewer --role verifier --template review --tier standard --cwd CWD --distinct")
            ["id"].as_u64().unwrap();
        let original = env.run(
            "obligation assign --formation watch --seat author --duty implement --summary original",
        )["id"]
            .as_u64()
            .unwrap();
        let mut delivered = original;
        let mut receipts = Vec::new();
        for (round, scope) in ["first-15-files", "recheck-2-changed-files"]
            .iter()
            .enumerate()
        {
            env.run(&format!(
                "obligation submit --obligation {delivered} --binding {author} --artifact {scope}"
            ));
            let review = env.run(&format!("obligation assign --formation watch --seat verifier --duty verify --against {delivered} --summary {scope}"))["id"]
                .as_u64()
                .unwrap();
            let values = [(206_390, 412_871), (43_706, 414_222)];
            let metrics = (round == 0 || measured).then_some(values[round]);
            receipts.push(env.observe(verifier, review, metrics));
            if round == 0 {
                env.run(&format!("obligation judge --obligation {review} --binding {verifier} --approved false --detail revise --repair author"));
                delivered = env.run(STATUS)["waiting"][0]["id"].as_u64().unwrap();
            } else {
                env.run(&format!("obligation judge --obligation {review} --binding {verifier} --approved true --detail checked"));
            }
        }
        let close = env.contrast(original);
        if measured {
            let review = &close["observer"]["review"];
            assert_eq!(review["outcome"], "completed_with_findings");
            assert!(review["receipt"]["received_at"].is_u64());
            let posts = env.inbox();
            let body = posts[0]["body"].as_str().unwrap();
            for clause in [
                "reviewed 15 files and rechecked 2 changed files",
                "206390 to 43706 ms (-162684 ms)",
                "412871 to 414222 tokens (+1351 tokens)",
                "Scope differs. CPU, other resources and cost unknown.",
            ] {
                assert!(body.contains(clause), "{body}");
            }
            let [before, after] = receipts.as_slice() else {
                panic!("expected two observation receipts");
            };
            assert!(body.contains(&format!("Binding #{}", before.binding)));
            assert!(body.contains(&format!("Observations #{} and #{}", before.id, after.id)));
            assert!(body.contains(&format!(
                "Verify Obligations #{} and #{}",
                before.obligation.unwrap(),
                after.obligation.unwrap()
            )));
            assert_eq!(posts.as_array().unwrap().len(), 1);
            assert_eq!(posts[0]["sequence"], review["post"]);
            assert_eq!(closed(env.launch("contrast")), close);
            assert_eq!(env.requests(), 1);
        } else {
            env.silent(&close);
        }
    }
}

#[test]
fn revisions() {
    for planned in [false, true] {
        let (env, original) = setup("--observer-after 1");
        let author = env.bind();
        env.approve(original, Some(author));
        if planned {
            let next = env.run(&format!("obligation assign --formation watch --seat author --duty implement --summary next-edition --continues {original} --reason scheduled-revision"));
            assert_eq!(next["continuation"]["predecessor"], original);
            env.approve(next["id"].as_u64().unwrap(), Some(author));
        }
        let close = env.contrast(original);
        env.silent(&close);
    }
}

impl Env {
    fn observe(&self, binding: u64, obligation: u64, metrics: Option<(u64, u64)>) -> Observation {
        Store::mutate(&self.p("state"), |store| {
            store.observe(Observation {
                id: 0,
                formation: "watch".into(),
                seat: "verifier".into(),
                binding,
                obligation: Some(obligation),
                delivery: Delivery::Completed,
                detail: "fixture review completed".into(),
                usage: metrics.map(|(_, total)| Usage {
                    total: Some(total),
                    ..Usage::default()
                }),
                elapsed: metrics.map(|(elapsed, _)| elapsed),
                at: None,
            })
        })
        .unwrap()
    }

    fn contrast(&self, original: u64) -> Value {
        self.run("material create --formation watch --author coordinator --name scope --body first:15-files;recheck:2-changed-files");
        self.duration(original, 1_001, 0);
        let close = closed(self.launch("contrast"));
        let prompt = fs::read_to_string(self.p("prompt.txt")).unwrap();
        for instruction in [
            "Use relevant entries in comparisons when present and check their scope and IDs.",
            "If comparisons is absent, empty or lacks the needed evidence",
            "Keep missing baselines or measurements unknown.",
            "scope of each measurement, units, change and supporting",
            "Disclose differences in scope and avoid inferring optimizations or savings",
            "Separate direct measurements from associations.",
            "CPU, other resource use and cost require their own evidence.",
            "Avoid fixed thresholds, scores, personnel evaluations, judgments of merit, causal claims or recommendations.",
            "Ordinary approval and a planned revision alone do not establish a measured change.",
            "Finish silently when there is no noteworthy evidenced change.",
            "1024 UTF-8 bytes maximum",
        ] {
            assert!(prompt.contains(instruction), "{prompt}");
        }
        assert!(close["observer"]["review"]["receipt"]["evidence_at"].is_u64());
        close
    }

    fn inbox(&self) -> Value {
        self.run("inbox --formation watch --reader coordinator")["posts"].clone()
    }

    fn silent(&self, close: &Value) {
        let review = &close["observer"]["review"];
        assert_eq!(review["outcome"], "completed_without_findings");
        assert!(review["receipt"]["received_at"].is_null());
        assert!(review["post"].is_null());
        assert!(self.inbox().as_array().unwrap().is_empty());
    }
}
