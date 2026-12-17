use super::{assign, obs, spec, task, tokens};
use hanlin::board::{Draft, Review, Submit};
use hanlin::error::Outcome;
use hanlin::model::Delivery;
use hanlin::store::Store;
use hanlin::view::Probe;
use serde_json::Value;
use std::fs;
use std::path::Path;

mod continuity;
mod contrast;
mod delay;
mod quality;
mod replacement;
mod timeline;

struct Fixture<'a>(&'a mut Store);

impl Fixture<'_> {
    fn bind(&mut self, seat: &str, worker: &str) -> Outcome<u64> {
        let mut req = assign("f1");
        req.seat = seat.into();
        req.worker = worker.into();
        self.0.bind(req).map(|binding| binding.id)
    }

    fn submit(&mut self, obligation: u64, binding: u64) -> Outcome<()> {
        self.0.submit(Submit {
            obligation,
            binding,
            artifact: "private artifact".into(),
            post: None,
        })?;
        Ok(())
    }

    fn verdict(&mut self, obligation: u64, binding: Option<u64>, approved: bool) -> Outcome<()> {
        self.0.judge(Review {
            obligation,
            binding,
            approved,
            detail: "private verdict".into(),
            repair: None,
        })?;
        Ok(())
    }

    fn post(&mut self, author: &str, binding: Option<u64>, reply: bool) -> Outcome<u64> {
        self.0
            .publish(Draft {
                formation: "f1".into(),
                author: author.into(),
                binding,
                key: format!("{author}-{reply}"),
                body: "private post".into(),
                mentions: vec!["author".into()],
                reply,
            })
            .map(|post| post.sequence)
    }

    fn record(&mut self, binding: u64, ob: u64, event: (Delivery, &str, u64)) -> Outcome<u64> {
        let (delivery, detail, at) = event;
        let mut item = obs(binding, Some(ob), delivery, None);
        item.detail = detail.into();
        item.at = Some(at);
        if delivery == Delivery::Completed && at == 30 {
            item.usage = Some(tokens(2, 3, 5));
        }
        self.0.observe(item).map(|item| item.id)
    }

    fn fixture(&mut self) -> Outcome<()> {
        self.0.define(spec())?;
        self.0.create(
            "f1",
            "private goal",
            vec![
                ("author".into(), "author".into()),
                ("verifier".into(), "verifier".into()),
                ("help".into(), "author".into()),
            ],
        )?;
        Ok(())
    }
}

fn dates(path: &Path, dates: &[(u64, Option<u64>)], unreported: Option<u64>) -> Vec<u8> {
    let mut book: Value = serde_json::from_slice(&fs::read(path).expect("ledger")).expect("JSON");
    for (id, created) in dates {
        book["obligations"][id.to_string()]["created"] = Value::from(*created);
    }
    if let Some(id) = unreported {
        let obs = book["observations"]
            .as_array_mut()
            .expect("observations")
            .iter_mut()
            .find(|obs| obs["id"] == id)
            .expect("legacy observation");
        obs.as_object_mut().expect("observation").remove("at");
    }
    let before = serde_json::to_vec(&book).expect("serializable");
    fs::write(path, &before).expect("isolated ledger");
    before
}

fn probe(since: Option<u64>, until: Option<u64>) -> Probe {
    Probe {
        formation: Some("f1".into()),
        since,
        until,
        ..Probe::default()
    }
}
