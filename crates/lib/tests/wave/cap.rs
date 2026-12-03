use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Assign;
use hanlin::model::{Candidate, Duty, Policy, State, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use hanlin::view::settled;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn bindreq(form: &str, seat: &str, worker: &str) -> Assign {
    Assign {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: "dual".to_owned(),
        tier: Some(Tier::Standard),
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: false,
    }
}

fn setup(store: &mut Store, form: &str, limit: Option<usize>) -> (u64, u64) {
    store
        .define(Spec {
            name: "dual".to_owned(),
            summary: "coding".to_owned(),
            tier: Some(Tier::Standard),
            supply: vec![cand(Vendor::Agy, "m1"), cand(Vendor::Codex, "m2")],
            charter: None,
            policy: Some(Policy::Autonomous),
        })
        .expect("define");
    let created = store
        .create(
            form,
            "bounded repairs",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )
        .expect("create");
    assert_eq!(created.repairs, 3);
    if let Some(cap) = limit {
        store.setrepairs(form, cap).expect("setrepairs");
    }
    let ba = store.bind(bindreq(form, "author", "wa")).expect("ba").id;
    let bv = store.bind(bindreq(form, "verifier", "wv")).expect("bv").id;
    (ba, bv)
}

fn startwork(store: &mut Store, form: &str) -> u64 {
    store
        .assign(Task {
            formation: form.to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Implement,
            summary: "build".to_owned(),
            post: None,
            artifact: None,
            against: None,
        })
        .expect("assign")
        .id
}

fn round(store: &mut Store, form: &str, bids: (u64, u64), step: (u64, &str)) -> u64 {
    let ((ba, bv), (work, note)) = (bids, step);
    store
        .submit(Submit {
            obligation: work,
            binding: ba,
            artifact: format!("art:{work}"),
            post: None,
        })
        .expect("submit");
    let ver = store
        .assign(Task {
            formation: form.to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: format!("verify {work}"),
            post: None,
            artifact: Some(format!("art:{work}")),
            against: Some(work),
        })
        .expect("assign verify");
    store
        .judge(Review {
            obligation: ver.id,
            binding: Some(bv),
            approved: false,
            detail: note.to_owned(),
            repair: Some("author".to_owned()),
        })
        .expect("judge");
    ver.id
}

#[test]
fn defaultcap() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let bids = setup(s, "f-def", None);
        let mut work = startwork(s, "f-def");
        for step in 1..=3 {
            let vid = round(s, "f-def", bids, (work, &format!("defect {step}")));
            let view = s.inspect("f-def")?;
            assert_eq!(view.waiting.len(), 1);
            assert_eq!(view.waiting[0].duty, Duty::Repair);
            assert_eq!(view.waiting[0].against, Some(vid));
            assert!(!settled(&view));
            work = view.waiting[0].id;
        }
        let last = round(s, "f-def", bids, (work, "still failing"));
        let view = s.inspect("f-def")?;
        assert!(view.waiting.is_empty() && view.closable && settled(&view));
        let post = s
            .ledger()
            .posts
            .iter()
            .find(|p| p.key == format!("ob-{last}-escalated"))
            .expect("escalated post");
        assert_eq!(post.author, "verifier");
        assert_eq!(post.binding, Some(bids.1));
        assert_eq!(post.mentions, vec!["coordinator"]);
        assert!(!post.reply);
        assert!(post.body.contains(&format!("#{last}")));
        assert!(post.body.contains("author"));
        assert!(post.body.contains("3"));
        assert!(post.body.contains("still failing"));

        let manual = s.assign(Task {
            formation: "f-def".to_owned(),
            seat: "author".to_owned(),
            duty: Duty::Repair,
            summary: "manual retry".to_owned(),
            post: None,
            artifact: None,
            against: Some(last),
        })?;
        assert_eq!(manual.duty, Duty::Repair);
        let after = round(s, "f-def", bids, (manual.id, "manual still failing"));
        let done = s.inspect("f-def")?;
        assert!(done.waiting.is_empty() && done.closable && settled(&done));
        assert!(
            s.ledger()
                .posts
                .iter()
                .any(|p| p.key == format!("ob-{after}-escalated"))
        );
        Ok(())
    })
    .expect("defaultcap");
}

#[test]
fn zerocap() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let bids = setup(s, "f-zero", Some(0));
        let work = startwork(s, "f-zero");
        let vid = round(s, "f-zero", bids, (work, "first miss"));
        let view = s.inspect("f-zero")?;
        assert!(view.waiting.is_empty() && view.closable && settled(&view));
        assert!(
            view.reviews
                .iter()
                .all(|o| o.duty != Duty::Repair && o.state == State::Rejected)
        );
        let post = s
            .ledger()
            .posts
            .iter()
            .find(|p| p.key == format!("ob-{vid}-escalated"))
            .expect("escalated");
        assert_eq!(post.mentions, vec!["coordinator"]);
        assert!(post.body.contains("(0)") && post.body.contains("first miss"));
        Ok(())
    })
    .expect("zerocap");
}

#[test]
fn customcaps() {
    for limit in [1usize, 2usize] {
        let dir = tempdir().expect("tempdir");
        let form = format!("f-{limit}");
        Store::mutate(dir.path(), |s| {
            let bids = setup(s, &form, Some(limit));
            let mut work = startwork(s, &form);
            for step in 0..limit {
                round(s, &form, bids, (work, &format!("miss {step}")));
                let view = s.inspect(&form)?;
                assert_eq!(view.waiting.len(), 1);
                assert_eq!(view.waiting[0].duty, Duty::Repair);
                work = view.waiting[0].id;
            }
            let last = round(s, &form, bids, (work, "exhausted"));
            let view = s.inspect(&form)?;
            assert!(view.waiting.is_empty() && settled(&view));
            let repairs = view
                .reviews
                .iter()
                .filter(|o| o.duty == Duty::Repair)
                .count();
            assert_eq!(repairs, limit);
            assert!(
                s.ledger()
                    .posts
                    .iter()
                    .any(|p| p.key == format!("ob-{last}-escalated"))
            );
            Ok(())
        })
        .expect("customcaps");
    }
}

#[test]
fn keycollision() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let (ba, bv) = setup(s, "f-col", Some(0));
        let work = startwork(s, "f-col");
        s.submit(Submit {
            obligation: work,
            binding: ba,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let ver = s.assign(Task {
            formation: "f-col".to_owned(),
            seat: "verifier".to_owned(),
            duty: Duty::Verify,
            summary: "verify".to_owned(),
            post: None,
            artifact: Some("art:1".to_owned()),
            against: Some(work),
        })?;
        s.publish(Draft {
            formation: "f-col".to_owned(),
            author: "author".to_owned(),
            binding: Some(ba),
            key: format!("ob-{}-escalated", ver.id),
            body: "unrelated note".to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        s.judge(Review {
            obligation: ver.id,
            binding: Some(bv),
            approved: false,
            detail: "blocking bug".to_owned(),
            repair: Some("author".to_owned()),
        })?;
        let view = s.inspect("f-col")?;
        assert!(view.waiting.is_empty() && view.closable && settled(&view));
        let posts = &s.ledger().posts;
        assert_eq!(posts.len(), 2);
        assert!(posts[0].mentions.is_empty());
        assert_eq!(posts[1].key, format!("ob-{}-escalated-2", ver.id));
        assert_eq!(posts[1].author, "verifier");
        assert_eq!(posts[1].binding, Some(bv));
        assert_eq!(posts[1].mentions, vec!["coordinator"]);
        assert!(!posts[1].reply);
        assert!(
            posts[1].body.contains(&format!("#{}", ver.id)) && posts[1].body.contains("author")
        );
        assert!(posts[1].body.contains("(0)") && posts[1].body.contains("blocking bug"));
        Ok(())
    })
    .expect("keycollision");
}
