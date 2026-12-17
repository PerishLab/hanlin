use super::{assign, spec, task};
use hanlin::board::Task;
use hanlin::model::{Delivery, Duty, Observation, Usage};
use hanlin::store::Store;
use tempfile::tempdir;

fn obs(binding: u64, oid: Option<u64>, delivery: Delivery, usage: Option<Usage>) -> Observation {
    Observation {
        id: 0,
        formation: "f1".into(),
        seat: "author".into(),
        binding,
        obligation: oid,
        delivery,
        detail: "turn".into(),
        usage,
        elapsed: None,
        at: None,
    }
}

fn tokens(input: u64, output: u64, total: u64) -> Usage {
    Usage {
        input: Some(input),
        cached: None,
        output: Some(output),
        reasoning: None,
        written: None,
        total: Some(total),
    }
}

#[test]
fn legacy() {
    let raw = r#"{"id":1,"formation":"f","seat":"author","binding":1,"obligation":1,"delivery":"completed","detail":"turn completed"}"#;
    let item: Observation = serde_json::from_str(raw).expect("obs");
    assert!(item.usage.is_none() && item.elapsed.is_none() && item.at.is_none());
    let value = serde_json::to_value(&item).expect("json");
    assert!(value.get("usage").is_none() && value.get("elapsed_ms").is_none());
    assert!(value.get("at").is_none());
}

#[test]
fn tally() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        s.create("f2", "g", vec![("author".into(), "author".into())])?;
        let b1 = s.bind(assign("f1"))?;
        let mut a2 = assign("f2");
        a2.worker = "w2".into();
        let b2 = s.bind(a2)?;
        let o1 = s.assign(task("f1"))?;
        let o2 = s.assign(Task {
            formation: "f2".into(),
            seat: "author".into(),
            duty: Duty::Verify,
            summary: "audit".into(),
            post: None,
            artifact: None,
            against: None,
        })?;
        let mut first = obs(
            b1.id,
            Some(o1.id),
            Delivery::Completed,
            Some(tokens(10, 4, 14)),
        );
        first.elapsed = Some(120);
        let seen = s.observe(first)?;
        assert!(seen.at.is_some());
        let mut ghost = obs(b1.id, Some(o1.id), Delivery::Completed, None);
        ghost.elapsed = Some(50);
        s.observe(ghost)?;
        s.observe(obs(b1.id, Some(o1.id), Delivery::Limited, None))?;
        let mut other = obs(b2.id, Some(o2.id), Delivery::Completed, None);
        other.formation = "f2".into();
        other.elapsed = Some(9);
        s.observe(other)?;
        let all = s.usage(None)?;
        assert_eq!(
            (
                all.stats.completed,
                all.stats.reported,
                all.stats.unreported
            ),
            (3, 1, 2)
        );
        assert_eq!(all.stats.limited, 1);
        assert_eq!(all.stats.elapsed, 179);
        assert_eq!(all.stats.duties.implement, 1);
        assert_eq!(all.stats.duties.verify, 1);
        let tokens = all.stats.tokens.expect("reported");
        assert_eq!(tokens.input, Some(10));
        assert_eq!(tokens.output, Some(4));
        assert_eq!(tokens.total, Some(14));
        assert_eq!(all.stats.coverage, Some(1.0 / 3.0));
        assert_eq!(all.open, 3);
        let f2 = all.formations.as_ref().expect("forms")["f2"].clone();
        assert_eq!(f2.reported, 0);
        assert!(f2.tokens.is_none());
        let scoped = s.usage(Some("f2"))?;
        assert_eq!(scoped.stats.completed, 1);
        assert_eq!(scoped.stats.reported, 0);
        assert!(scoped.stats.tokens.is_none());
        assert!(scoped.render().contains("unreported"));
        let err = s.usage(Some("ghost")).expect_err("missing");
        assert!(err.to_string().contains("unknown formation"));
        Ok(())
    })
    .expect("tally");
}

#[test]
fn clock() {
    assert_eq!(
        hanlin::view::instant("1700000000").expect("sec"),
        1_700_000_000_000
    );
    assert_eq!(
        hanlin::view::instant("1700000000000").expect("ms"),
        1_700_000_000_000
    );
    assert_eq!(hanlin::view::instant("1970-01-01").expect("day"), 0);
    assert_eq!(
        hanlin::view::instant("1970-01-01T00:00:01Z").expect("rfc"),
        1000
    );
}

#[test]
fn priced() {
    let dir = tempdir().expect("tempdir");
    let card = dir.path().join("rates.toml");
    std::fs::write(
        &card,
        r#"
[[rates]]
match = "agy:gemini-4-hydrogen-high"
billing = "metered"
currency = "CNY"
input = 2.0
cached = 0.2
output = 8.0

[[rates]]
match = "codex:*"
billing = "subscription"
"#,
    )
    .expect("rates");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create("f1", "g", vec![("author".into(), "author".into())])?;
        let b1 = s.bind(assign("f1"))?;
        let o1 = s.assign(task("f1"))?;
        let mut usage = tokens(1_000_000, 500_000, 1_500_000);
        usage.cached = Some(100_000);
        s.observe(obs(b1.id, Some(o1.id), Delivery::Completed, Some(usage)))?;
        let probe = hanlin::view::Probe {
            card: hanlin::view::Card::open(dir.path(), Some(&card))?,
            ..hanlin::view::Probe::default()
        };
        let report = s.report(probe)?;
        assert_eq!(report.priced, 1);
        assert_eq!(report.subscribed, 0);
        assert_eq!(report.open, 0);
        assert_eq!(report.costs.get("CNY").copied(), Some(5.82));
        let row = report
            .tiers
            .iter()
            .find(|r| r.vendor == "agy")
            .expect("row");
        assert_eq!(row.billing, hanlin::view::Billing::Priced);
        assert_eq!(row.currency.as_deref(), Some("CNY"));
        Ok(())
    })
    .expect("priced");
}

#[test]
fn pass() {
    use hanlin::board::{Review, Task};
    use hanlin::model::State;
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(spec())?;
        s.create(
            "f1",
            "g",
            vec![
                ("author".into(), "author".into()),
                ("verifier".into(), "verifier".into()),
            ],
        )?;
        let ba = s.bind(assign("f1"))?;
        let mut vr = assign("f1");
        vr.seat = "verifier".into();
        vr.worker = "w2".into();
        vr.role = Some("verifier".into());
        let bv = s.bind(vr)?;
        let first = s.assign(task("f1"))?;
        s.judge(Review {
            obligation: first.id,
            binding: None,
            approved: true,
            detail: "ok".into(),
            repair: None,
        })?;
        let second = s.assign(task("f1"))?;
        s.submit(hanlin::board::Submit {
            obligation: second.id,
            binding: ba.id,
            artifact: "a".into(),
            post: None,
        })?;
        let v1 = s.assign(Task {
            formation: "f1".into(),
            seat: "verifier".into(),
            duty: Duty::Verify,
            summary: "audit".into(),
            post: None,
            artifact: None,
            against: Some(second.id),
        })?;
        s.judge(Review {
            obligation: v1.id,
            binding: Some(bv.id),
            approved: false,
            detail: "fix".into(),
            repair: Some("author".into()),
        })?;
        let repair = s
            .ledger()
            .obligations
            .values()
            .find(|o| o.duty == Duty::Repair)
            .expect("repair")
            .clone();
        s.submit(hanlin::board::Submit {
            obligation: repair.id,
            binding: ba.id,
            artifact: "b".into(),
            post: None,
        })?;
        let v2 = s.assign(Task {
            formation: "f1".into(),
            seat: "verifier".into(),
            duty: Duty::Verify,
            summary: "recheck".into(),
            post: None,
            artifact: None,
            against: Some(repair.id),
        })?;
        s.judge(Review {
            obligation: v2.id,
            binding: Some(bv.id),
            approved: true,
            detail: "ok".into(),
            repair: None,
        })?;
        let q = s.usage(None)?.quality;
        assert_eq!(q.settled, 2);
        assert_eq!(q.approved, 2);
        assert_eq!(q.rejected, 0);
        assert_eq!(q.clean, 1);
        assert_eq!(q.repairs, 1);
        assert_eq!(q.rate, Some(0.5));
        assert_eq!(q.mean, Some(0.5));
        assert_eq!(
            s.ledger().obligations.get(&second.id).expect("o").state,
            State::Rejected
        );
        Ok(())
    })
    .expect("pass");
}

mod comparisons;
mod evaluation;
mod reconcile;
mod responsibility;
mod valuation;
