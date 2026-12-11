use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine;
use hanlin::model::{Candidate, Delivery, Duty, Observation, Origin, Policy, Tier, Vendor};
use hanlin::mount::{MAXBYTES, MAXROWS, Request, Response, VERSION};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::{TempDir, tempdir};

pub(crate) struct Fixture {
    pub dir: TempDir,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        Store::mutate(dir.path(), |s| {
            s.define(Spec {
                name: "core".to_owned(),
                summary: "coding".to_owned(),
                tier: Some(Tier::Standard),
                supply: vec![
                    Candidate {
                        vendor: Vendor::Agy,
                        model: "gemini-4-argon-medium".to_owned(),
                        effort: None,
                        healthy: true,
                    },
                    Candidate {
                        vendor: Vendor::Codex,
                        model: "gpt-6.2-sol".to_owned(),
                        effort: None,
                        healthy: true,
                    },
                ],
                charter: None,
                policy: Some(Policy::Autonomous),
            })
        })
        .expect("template");
        Self { dir }
    }

    pub(crate) fn query(&self, origin: Origin, page: &str, cursor: Option<String>) -> Response {
        let req = Request {
            version: VERSION,
            origin,
            page: page.to_owned(),
            cursor,
        };
        Store::query(self.dir.path(), |s| s.mount(&req)).expect("mount ok")
    }
}

pub(crate) fn orig(runtime: &str, namespace: &str, session: &str) -> Origin {
    Origin::new(runtime, namespace, session).expect("origin")
}

pub(crate) fn bindreq(formation: &str, seat: &str, worker: &str) -> engine::Request {
    engine::Request {
        formation: formation.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "core".to_owned(),
        tier: None,
        pin: None,
        entry: "default".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: false,
    }
}

pub(crate) fn bounded(resp: &Response) {
    assert_eq!(resp.version, VERSION);
    assert!(resp.rows.len() <= MAXROWS);
    let encoded = serde_json::to_string(resp).expect("encode");
    assert!(encoded.len() < MAXBYTES, "bytes: {}", encoded.len());
}

#[test]
fn navigation() {
    let fix = Fixture::new();
    let src = orig("codex", "lab", "A");
    let vob = Store::mutate(fix.dir.path(), |s| {
        let pair = vec![
            ("author".to_owned(), "author".to_owned()),
            ("verifier".to_owned(), "verifier".to_owned()),
        ];
        s.establish("f-ok", "shipped", pair.clone(), Some(src.clone()))?;
        let b1 = s.bind(bindreq("f-ok", "author", "w1"))?;
        let o1 = s.assign(Task {
            formation: "f-ok".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "build ok".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: o1.id,
            binding: b1.id,
            artifact: "commit:ok".to_owned(),
            post: None,
        })?;
        let bv = s.bind(bindreq("f-ok", "verifier", "wv1"))?;
        let ov = s.assign(Task {
            formation: "f-ok".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "check ok".to_owned(),
            post: None,
            artifact: Some("commit:ok".to_owned()),
            against: Some(o1.id),
        })?;
        s.judge(Review {
            obligation: ov.id,
            binding: Some(bv.id),
            approved: true,
            detail: "lgtm".to_owned(),
            repair: None,
        })?;
        s.close("f-ok")?;

        s.establish("f-ver", "verify target", pair, Some(src.clone()))?;
        let ba = s.bind(bindreq("f-ver", "author", "w2"))?;
        let p1 = s.publish(Draft {
            formation: "f-ver".to_owned(),
            author: "author".to_owned(),
            binding: Some(ba.id),
            key: "done".to_owned(),
            body: "ready for review".to_owned(),
            mentions: vec!["verifier".to_owned()],
            reply: false,
        })?;
        let oa = s.assign(Task {
            formation: "f-ver".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "build ver".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: oa.id,
            binding: ba.id,
            artifact: "commit:ver".to_owned(),
            post: Some(p1.sequence),
        })?;
        let ov2 = s.assign(Task {
            formation: "f-ver".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "verify ver".to_owned(),
            post: Some(p1.sequence),
            artifact: Some("commit:ver".to_owned()),
            against: Some(oa.id),
        })?;
        Ok(ov2.id)
    })
    .expect("setup");

    let two = fix.query(src.clone(), "root", None);
    bounded(&two);
    assert_eq!(two.summary, "2 个编组 · 1 项待复核");
    assert_eq!(two.title, "Hanlin");
    assert_eq!(two.rows[0].id, "formation:f-ver");
    assert_eq!(two.rows[1].id, "formation:f-ok");

    let verdetail = fix.query(src.clone(), two.rows[0].page.as_deref().expect("ver"), None);
    let obrow = verdetail
        .rows
        .iter()
        .find(|r| r.id == format!("obligation:{vob}"))
        .expect("verify obligation");
    let obpage = fix.query(src.clone(), obrow.page.as_deref().expect("ob"), None);
    let permalink = obpage
        .rows
        .iter()
        .find(|r| r.id == "ob:post")
        .and_then(|r| r.page.as_deref())
        .expect("post link");
    let entry = fix.query(src.clone(), permalink, None);
    assert_eq!(entry.title, "f-ver #1");
    assert!(entry.rows.iter().any(|r| r.text == "ready for review"));

    Store::mutate(fix.dir.path(), |s| {
        s.establish(
            "f-judge",
            "judge target",
            vec![("author".to_owned(), "author".to_owned())],
            Some(src.clone()),
        )?;
        let bj = s.bind(bindreq("f-judge", "author", "w3"))?;
        let oj = s.assign(Task {
            formation: "f-judge".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "needs judge".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.submit(Submit {
            obligation: oj.id,
            binding: bj.id,
            artifact: "commit:judge".to_owned(),
            post: None,
        })?;
        s.establish(
            "f-unk",
            "unknown target",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("helper".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
            Some(src.clone()),
        )?;
        let bu = s.bind(bindreq("f-unk", "author", "w4"))?;
        let bh = s.bind(bindreq("f-unk", "helper", "w5"))?;
        let ou = s.assign(Task {
            formation: "f-unk".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "in flight".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })?;
        s.observe(Observation {
            id: 0,
            formation: "f-unk".to_owned(),
            seat: "author".to_owned(),
            binding: bu.id,
            obligation: Some(ou.id),
            delivery: Delivery::Unknown,
            detail: "pipe eof".to_owned(),
            usage: None,
            elapsed: None,
            at: None,
        })?;
        s.stale("f-unk", "helper", bh.id)?;
        Ok(())
    })
    .expect("more");

    let all = fix.query(src.clone(), "root", None);
    assert!(all.summary.contains("4 个编组") && all.summary.contains("执行未知"));
    let ids: Vec<&str> = all.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "formation:f-unk",
            "formation:f-judge",
            "formation:f-ver",
            "formation:f-ok"
        ]
    );
    let unkdetail = fix.query(src.clone(), all.rows[0].page.as_deref().expect("unk"), None);
    assert!(
        unkdetail
            .rows
            .iter()
            .any(|r| r.text.contains("执行未知(unknown)"))
    );
    assert!(unkdetail.rows.iter().any(|r| r.id == "stale:helper"));
    assert!(
        unkdetail
            .rows
            .iter()
            .any(|r| r.id == "seat:verifier" && r.text.contains("vacant"))
    );
    let judgment = fix.query(src, all.rows[1].page.as_deref().expect("judge"), None);
    assert!(
        judgment
            .rows
            .iter()
            .any(|r| r.text.contains("待协调者裁决"))
    );
    assert!(serde_json::from_str::<Request>(r#"[1,["codex","lab","A"],"root",null]"#).is_err());
    assert!(
        serde_json::from_str::<Request>(
            r#"{"version":1,"origin":["codex","lab","A"],"page":"root"}"#
        )
        .is_err()
    );
}
