use super::*;
use crate::board::{Review, Submit, Task};
use crate::engine::Request;
use crate::model::{Delivery, Observation, Tier};
use crate::store::Store;
use crate::template::Spec;

fn sample(seat: &str, binding: u64, delivery: Delivery) -> Observation {
    Observation {
        id: 0,
        formation: "f".to_owned(),
        seat: seat.to_owned(),
        binding,
        obligation: None,
        delivery,
        detail: "sample".to_owned(),
        usage: None,
        elapsed: None,
        at: None,
    }
}

fn bind(store: &mut Store, seat: &str, worker: &str) -> u64 {
    store
        .bind(Request {
            formation: "f".to_owned(),
            seat: seat.to_owned(),
            worker: worker.to_owned(),
            role: None,
            template: "tpl".to_owned(),
            tier: Some(Tier::Standard),
            pin: None,
            entry: "resident".to_owned(),
            confirmed: None,
            session: None,
            cwd: None,
            distinct: false,
        })
        .expect("binding")
        .id
}

fn setup() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("ledger directory");
    let candidate = serde_json::from_value(json!({
        "vendor": "codex", "model": "gpt-6.2-sol", "healthy": true
    }))
    .expect("candidate");
    Store::mutate(dir.path(), |store| {
        store.define(Spec {
            name: "tpl".to_owned(),
            summary: String::new(),
            tier: Some(Tier::Standard),
            supply: vec![candidate],
            policy: None,
            charter: None,
        })?;
        store.create(
            "f",
            "goal",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        Ok(())
    })
    .expect("formation setup");
    dir
}

#[test]
fn selective() {
    let dir = setup();
    Store::mutate(dir.path(), |store| {
        let idle = bind(store, "author", "idle");
        store.release("f", "author", idle)?;
        let old = bind(store, "author", "old");
        assert!(
            store
                .ledger
                .gather(&store.ledger.formations["f"], 0)
                .is_none()
        );
        let replaced = store.observe(sample("author", old, Delivery::Limited))?;
        store.revoke("f", "author")?;
        let next = bind(store, "author", "next");
        store.redirect(("f", "author", next), old, Some(replaced.id));
        let form = &store.ledger.formations["f"];
        assert!(store.ledger.gather(form, 0).is_none());

        store.observe(sample("author", old, Delivery::Limited))?;
        let unknown = store.observe(sample("author", next, Delivery::Unknown))?;
        let form = &store.ledger.formations["f"];
        let delta = store.ledger.gather(form, 0).expect("new current anomaly");
        let observations = delta.facts["observations"]
            .as_array()
            .expect("observations");
        let ids: Vec<_> = observations.iter().map(|obs| &obs["evidence"]).collect();
        assert_eq!(ids, [&json!(format!("Observation #{}", unknown.id))]);
        assert_eq!(delta.facts["replaced_bindings"], json!([]));
        store.open("f")?.observer.watermark = delta.mark;
        let form = &store.ledger.formations["f"];
        assert!(store.ledger.gather(form, 0).is_none());
        Ok(())
    })
    .expect("observer scan");
}

#[test]
fn handoff() -> crate::error::Outcome<()> {
    let dir = setup();
    let (obligation, old, next) = Store::mutate(dir.path(), |store| {
        let obligation = store
            .assign(Task {
                formation: "f".into(),
                seat: "author".into(),
                duty: Duty::Implement,
                summary: "work".into(),
                post: None,
                artifact: None,
                against: None,
            })?
            .id;
        store
            .ledger
            .obligations
            .get_mut(&obligation)
            .unwrap()
            .created = Some(0);
        store.open("f")?.observer.after = 10;
        let old = bind(store, "author", "old");
        record(store, obligation, old, (Delivery::Failed, 1_000))?;
        ack(store, 1_000);
        store.revoke("f", "author")?;
        let next = bind(store, "author", "next");
        store.flight("f", "author", (next, obligation))?;
        let unknown = ack(store, 1_000_000);
        let row = &unknown["progress"][0];
        assert_eq!(row["execution"], "unknown");
        assert_eq!(row["current_binding"], next);
        assert!(row["latest_observation"].is_null());
        assert!(row["observation_age_secs"].is_null());
        assert_eq!(row["obligation_age_secs"], 1_000);
        assert_eq!(row["superseded_failure"]["binding"], old);
        assert_eq!(unknown["timeouts"], json!([]));
        Ok((obligation, old, next))
    })?;

    Store::mutate(dir.path(), |store| {
        let queued = record(store, obligation, next, (Delivery::Queued, 1_000_050))?;
        store
            .ledger
            .observations
            .iter_mut()
            .find(|obs| obs.id == queued.id)
            .unwrap()
            .at = None;
        let form = &store.ledger.formations["f"];
        let rows = store.ledger.progress(form, Some(1_000_090));
        assert_eq!(rows[0].execution, Delivery::Unknown);
        assert!(rows[0].elapsed.is_none());
        let start = record(store, obligation, next, (Delivery::Started, 1_000_100))?;
        let late = record(store, obligation, old, (Delivery::Failed, 900))?;
        store.ledger.observations.reverse();
        let form = &store.ledger.formations["f"];
        assert!(store.ledger.gather(form, 1_001_000).is_none());
        let row = &store.ledger.progress(form, Some(1_001_000))[0];
        assert_eq!(row.execution, Delivery::Started);
        assert_eq!(row.observation.as_ref().unwrap().id, start.id);
        assert_eq!(row.superseded.as_ref().unwrap().id, late.id);
        assert_eq!(row.elapsed, Some(0));
        let stalled = ack(store, 1_011_000);
        assert_eq!(stalled["timeouts"][0]["basis"], "current_observation");
        assert_eq!(stalled["timeouts"][0]["seconds"], 10);
        assert_eq!(stalled["observations"], json!([]));
        let failure = record(store, obligation, next, (Delivery::Limited, 1_011_100))?;
        record(store, obligation, old, (Delivery::Failed, 500))?;
        store.open("f")?.observer.wake = Some(1_011_000);
        let form = &store.ledger.formations["f"];
        assert!(store.ledger.gather(form, 1_011_999).is_none());
        assert!(store.ledger.unreported(form));
        let limited = ack(store, 1_191_000);
        assert_eq!(limited["observations"].as_array().unwrap().len(), 1);
        assert_eq!(limited["observations"][0]["delivery"], "limited");
        assert_eq!(limited["observations"][0]["at"], 1_011_100);
        assert_eq!(limited["progress"][0]["current_failure"]["id"], failure.id);
        assert_eq!(limited["timeouts"], json!([]));
        Ok(())
    })?;

    Store::mutate(dir.path(), |store| {
        let form = &store.ledger.formations["f"];
        assert!(!store.ledger.unreported(form));
        assert!(store.ledger.gather(form, 1_300_000).is_none());
        store.submit(Submit {
            obligation,
            binding: next,
            artifact: "result".into(),
            post: None,
        })?;
        store.judge(Review {
            obligation,
            binding: None,
            approved: true,
            detail: "accepted".into(),
            repair: None,
        })?;
        store.close("f")?;
        let view = store.inspect("f")?;
        assert_eq!(view.status, Status::Closed);
        assert_eq!(view.progress[0].state, State::Approved);
        assert_eq!(view.progress[0].submission, Some(next));
        assert!(view.progress[0].age.is_none());
        assert!(
            store
                .ledger
                .gather(&store.ledger.formations["f"], 2_000_000)
                .is_none()
        );
        Ok(())
    })
}

fn record(
    store: &mut Store,
    obligation: u64,
    binding: u64,
    event: (Delivery, u64),
) -> crate::error::Outcome<Observation> {
    let mut observation = sample("author", binding, event.0);
    observation.obligation = Some(obligation);
    observation.at = Some(event.1);
    store.observe(observation)
}

fn ack(store: &mut Store, now: u64) -> Value {
    let delta = store
        .ledger
        .gather(&store.ledger.formations["f"], now)
        .expect("observer delta");
    store.open("f").unwrap().observer.watermark = delta.mark;
    delta.facts
}
