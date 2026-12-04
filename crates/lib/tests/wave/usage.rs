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
    }
}

fn tokens(input: u64, output: u64, total: u64) -> Usage {
    Usage {
        input: Some(input),
        cached: None,
        output: Some(output),
        reasoning: None,
        total: Some(total),
    }
}

#[test]
fn legacy() {
    let raw = r#"{"id":1,"formation":"f","seat":"author","binding":1,"obligation":1,"delivery":"completed","detail":"turn completed"}"#;
    let item: Observation = serde_json::from_str(raw).expect("obs");
    assert!(item.usage.is_none() && item.elapsed.is_none());
    let value = serde_json::to_value(&item).expect("json");
    assert!(value.get("usage").is_none() && value.get("elapsed_ms").is_none());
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
        s.observe(first)?;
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
