use super::{assign, spec, task};
use hanlin::board::{Block, Draft};
use hanlin::model::{Callback, Caller, Change, State, Vendor};
use hanlin::store::Store;
use serde_json::Value;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::tempdir;

pub(super) fn refusal(home: &std::path::Path, view: &hanlin::model::View) {
    assert_eq!(view.blocked.len(), 1);
    let event = &view.escalations[0];
    assert!(event.manual);
    Store::mutate(home, |s| {
        let receipt = s.acknowledge(event.obligation, event.block.expect("block"))?;
        assert!(receipt.acknowledged.is_some());
        assert_eq!(s.ledger().obligations[&event.obligation], view.blocked[0]);
        Ok(())
    })
    .expect("acknowledge refusal");
}

fn start(s: &mut Store, caller: Option<Caller>) -> (u64, u64) {
    s.create("f", "scope", vec![("author".into(), "author".into())])
        .unwrap();
    s.attach("f", caller, false).unwrap();
    s.define(spec()).unwrap();
    let binding = s.bind(assign("f")).unwrap().id;
    (s.assign(task("f")).unwrap().id, binding)
}

fn pause(s: &mut Store, pair: (u64, u64)) -> (u64, SystemTime) {
    s.block(Block {
        obligation: pair.0,
        binding: pair.1,
        reason: "scope".into(),
        post: None,
    })
    .unwrap();
    let t = s.ledger().transitions.last().unwrap();
    assert_eq!(t.change, Change::Blocked);
    (t.id, UNIX_EPOCH + Duration::from_millis(t.at + 300_000))
}

fn resume(s: &mut Store, key: &str) {
    s.publish(Draft {
        formation: "f".into(),
        author: "coordinator".into(),
        binding: None,
        key: key.into(),
        body: "continue".into(),
        mentions: vec!["author".into()],
        reply: false,
    })
    .unwrap();
}

#[test]
fn requests() {
    let dir = tempdir().unwrap();
    Store::mutate(dir.path(), |s| {
        let pair = start(s, None);
        let (block, due) = pause(s, pair);
        let publish = |key: &str| Draft {
            formation: "f".into(),
            author: "author".into(),
            binding: Some(pair.1),
            key: key.into(),
            body: "@coordinator scope".into(),
            mentions: vec!["coordinator".into()],
            reply: false,
        };
        s.publish(publish("before"))?;
        let first = s.acknowledge(pair.0, block)?;
        let request = s.publish(publish("after"))?;
        assert_eq!(s.publish(publish("after"))?, request);
        assert!(s.reminders("f", due)?.is_empty());
        let view = s.inspect("f")?;
        assert_eq!(view.sequence, 2);
        assert_eq!(view.posts[1].callback, Some(Callback::Unbound));
        assert!(view.posts[1].manual);
        let event = &view.escalations[0];
        assert!(event.current && event.elapsed.is_some());
        assert_eq!(event.waiting, first.waiting);
        assert_eq!(event.subsequent, [2]);
        assert!(event.summary.contains("接手后未恢复时长"));
        resume(s, "resume");
        s.publish(publish("later"))?;
        let ended = &s.inspect("f")?.escalations[0];
        assert_eq!(ended.subsequent, [2]);
        assert_eq!(
            ended.elapsed,
            Some((ended.resumed.unwrap() - ended.acknowledged.unwrap()) / 1000)
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn threshold() {
    let dir = tempdir().unwrap();
    let home = dir.path();
    let due = Store::mutate(home, |s| {
        let pair = start(s, None);
        let (id, due) = pause(s, pair);
        let ob = s.ledger().obligations[&pair.0].clone();
        s.reminders("f", due - Duration::from_millis(1))?;
        assert!(s.ledger().posts.is_empty());
        assert!(s.reminders("f", due)?.is_empty());
        let view = s.inspect("f")?;
        let e = &view.escalations[0];
        assert!(e.manual && e.current);
        assert_eq!(e.initial, Some(Callback::Unbound));
        assert!(e.summary.contains("即时通知 未绑定"));
        assert!(e.summary.contains("需主动跟进 是"));
        assert_eq!(e.block, Some(id));
        let reminder = e.reminder.as_ref().unwrap();
        assert_eq!(reminder.at, e.started.unwrap() + 300_000);
        assert_eq!(reminder.callback, Callback::Unbound);
        let post = &s.ledger().posts[0];
        assert_eq!(post.sequence, reminder.post);
        assert_eq!(post.mentions, ["coordinator"]);
        assert!(post.body.contains("Manual follow-up"));
        assert_eq!(s.ledger().obligations[&pair.0], ob);
        Ok(due)
    })
    .unwrap();
    Store::mutate(home, |s| {
        s.reminders("f", due + Duration::from_secs(3600))?;
        assert_eq!(s.ledger().posts.len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn repetition() {
    let dir = tempdir().unwrap();
    Store::mutate(dir.path(), |s| {
        let pair = start(s, None);
        let (first, due) = pause(s, pair);
        let receipt = s.acknowledge(pair.0, first)?;
        assert!(receipt.summary.contains("已接手"));
        assert_eq!(s.acknowledge(pair.0, first)?, receipt);
        assert_eq!(s.ledger().obligations[&pair.0].state, State::Blocked);
        s.reminders("f", due)?;
        assert!(s.ledger().posts.is_empty());
        resume(s, "first");
        assert!(s.acknowledge(pair.0, first).is_err());
        let (second, due) = pause(s, pair);
        assert!(s.acknowledge(pair.0, first).is_err());
        resume(s, "second");
        s.reminders("f", due)?;
        assert_eq!(s.ledger().posts.len(), 2);
        let (third, due) = pause(s, pair);
        assert!(s.acknowledge(pair.0, second).is_err());
        s.reminders("f", due)?;
        let items = s.inspect("f")?.escalations;
        assert_eq!(items.len(), 3);
        assert!(!items[0].current && items[0].acknowledged.is_some());
        assert!(items[0].resumed.is_some());
        assert!(items[1].resumed.is_some());
        assert!(items[2].resumed.is_none());
        assert!(!items[1].current && items[1].reminder.is_none());
        assert_eq!(items[2].block, Some(third));
        assert!(items[2].current && items[2].reminder.is_some());
        assert!(items[2].acknowledged.is_none());
        Ok(())
    })
    .unwrap();
}

fn caller(target: &str) -> Caller {
    Caller {
        vendor: Vendor::Codex,
        target: target.into(),
        cursor: 0,
        digest: None,
        error: None,
        instance: None,
        held: None,
        withheld: None,
    }
}

#[test]
fn destination() {
    let dir = tempdir().unwrap();
    Store::mutate(dir.path(), |s| {
        let pair = start(s, Some(caller("first")));
        let (_, due) = pause(s, pair);
        let target = caller("second");
        s.attach("f", Some(target.clone()), true)?;
        assert!(s.reminders("f", due)?.is_empty());
        assert_eq!(
            s.inspect("f")?.escalations[0].initial,
            Some(Callback::Changed)
        );
        resume(s, "first");
        let (_, due) = pause(s, pair);
        s.quarantine("f", &target, 1, "unknown")?;
        assert!(s.reminders("f", due)?.is_empty());
        let items = s.inspect("f")?.escalations;
        assert_eq!(items[1].initial, Some(Callback::Withheld));
        assert_eq!(
            items[0].reminder.as_ref().unwrap().callback,
            Callback::Changed
        );
        assert_eq!(
            items[1].reminder.as_ref().unwrap().callback,
            Callback::Withheld
        );
        assert!(items[1].manual);
        Ok(())
    })
    .unwrap();
}

#[test]
fn legacy() {
    for key in ["watches", "transitions", "closed"] {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let due = Store::mutate(home, |s| {
            let pair = start(s, None);
            Ok(pause(s, pair).1)
        })
        .unwrap();
        let path = home.join("ledger.json");
        let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        if key == "closed" {
            data["formations"]["f"]["status"] = Value::from("closed");
        } else {
            data.as_object_mut().unwrap().remove(key);
        }
        fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
        Store::mutate(home, |s| {
            s.reminders("f", due)?;
            assert!(s.ledger().posts.is_empty());
            let event = &s.inspect("f")?.escalations[0];
            assert_eq!(event.current, key != "closed");
            assert!(event.resumed.is_none());
            assert_eq!(event.waiting.is_none(), key != "watches");
            Ok(())
        })
        .unwrap();
    }
}
