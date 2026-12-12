use super::super::{assign, obs, spec, task};
use hanlin::board::{Review, Task};
use hanlin::error::Outcome;
use hanlin::model::{Candidate, Delivery, Duty, Observation, Tier, Usage, Vendor};
use hanlin::store::Store;
use std::path::Path;

fn tokens([input, cached, written]: [u64; 3], [output, reasoning]: [u64; 2], total: u64) -> Usage {
    Usage {
        input: Some(input),
        cached: Some(cached),
        written: Some(written),
        output: Some(output),
        reasoning: Some(reasoning),
        total: Some(total),
    }
}

pub(super) fn seed(home: &Path) -> Outcome<()> {
    Store::mutate(home, |s| {
        for (name, vendor, tier) in [
            ("codex", Vendor::Codex, Tier::Heavy),
            ("grok", Vendor::Grok, Tier::Standard),
        ] {
            s.define(hanlin::template::Spec {
                name: name.into(),
                tier: Some(tier),
                supply: vec![Candidate {
                    vendor,
                    model: "fixture".into(),
                    effort: None,
                    healthy: true,
                }],
                ..spec()
            })?;
        }
        s.define(spec())?;
        for id in ["f1", "f2", "outside", "empty"] {
            s.create(id, "fixture", vec![("author".into(), "author".into())])?;
        }
        let old = s.bind(assign("f1"))?;
        let work = s.assign(task("f1"))?;
        let first = |delivery, usage| obs(old.id, Some(work.id), delivery, usage);
        s.observe(stamp(first(Delivery::Queued, None), 9, "dispatched"))?;
        let done = first(Delivery::Completed, Some(tokens([10, 80, 10], [4, 6], 14)));
        s.observe(stamp(done, 10, "turn completed"))?;
        s.observe(stamp(
            first(Delivery::Failed, None),
            10,
            "private runtime detail",
        ))?;
        s.revoke("f1", "author")?;
        let codex = |form| hanlin::engine::Request {
            template: "codex".into(),
            tier: Some(Tier::Heavy),
            worker: format!("codex-{form}"),
            entry: "codex-app-server".into(),
            ..assign(form)
        };
        let next = s.bind(codex("f1"))?;
        let row = |delivery, usage| obs(next.id, Some(work.id), delivery, usage);
        s.observe(stamp(row(Delivery::Queued, None), 11, "dispatched"))?;
        let done = row(
            Delivery::Completed,
            Some(tokens([100, 80, 0], [30, 5], 130)),
        );
        s.observe(stamp(done, 12, "turn completed"))?;
        s.observe(stamp(row(Delivery::Queued, None), 12, "reminder"))?;
        let missing = row(Delivery::Completed, Some(Usage::default()));
        s.observe(stamp(missing, 13, "turn completed"))?;
        s.observe(stamp(row(Delivery::Failed, None), 13, "unconfirmed cause"))?;
        s.observe(stamp(row(Delivery::Queued, None), 14, "dispatched"))?;
        let partial = Usage {
            input: Some(50),
            output: Some(7),
            ..Usage::default()
        };
        s.observe(stamp(
            row(Delivery::Completed, Some(partial)),
            14,
            "turn completed",
        ))?;
        let other = s.assign(task("f1"))?;
        let ordinary = |delivery, usage| obs(next.id, Some(other.id), delivery, usage);
        s.observe(stamp(ordinary(Delivery::Queued, None), 15, "dispatched"))?;
        let nudge = obs(next.id, None, Delivery::Accepted, None);
        s.observe(stamp(nudge, 15, "busy_append"))?;
        let mixed = ordinary(
            Delivery::Completed,
            Some(tokens([200, 150, 0], [25, 5], 225)),
        );
        s.observe(stamp(mixed, 16, "turn completed"))?;
        let invalid = ordinary(Delivery::Completed, Some(tokens([1, 9, 0], [1, 2], 2)));
        s.observe(stamp(invalid, 21, "turn completed"))?;
        s.judge(Review {
            obligation: work.id,
            binding: None,
            approved: true,
            detail: "private verdict detail".into(),
            repair: None,
        })?;

        let grok = s.bind(hanlin::engine::Request {
            template: "grok".into(),
            worker: "grok-f2".into(),
            entry: "grok-acp".into(),
            ..assign("f2")
        })?;
        let verify = s.assign(Task {
            duty: Duty::Verify,
            ..task("f2")
        })?;
        let other = |usage| Observation {
            formation: "f2".into(),
            ..obs(grok.id, Some(verify.id), Delivery::Completed, usage)
        };
        let unknown = Usage {
            input: Some(300),
            cached: Some(5),
            output: Some(10),
            reasoning: Some(0),
            ..Usage::default()
        };
        s.observe(stamp(other(Some(unknown)), 19, "turn completed"))?;
        s.observe(stamp(other(None), 20, "turn completed"))?;
        let outside = s.bind(codex("outside"))?;
        let secret = Observation {
            formation: "outside".into(),
            ..obs(
                outside.id,
                None,
                Delivery::Completed,
                Some(tokens([999, 900, 0], [30, 0], 1029)),
            )
        };
        s.observe(stamp(secret, 15, "outside detail"))?;
        Ok(())
    })
}

fn stamp(mut item: Observation, at: u64, detail: &str) -> Observation {
    item.at = Some(at);
    item.detail = detail.into();
    item
}
