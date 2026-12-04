use hanlin::board::{Draft, Review, Submit, Task};
use hanlin::engine::Request;
use hanlin::error::{Class, Outcome};
use hanlin::model::{Candidate, Duty, Policy, Post, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy,
    }
}

fn assign(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: tpl.to_owned(),
        tier: None,
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

fn task(form: &str, seat: &str, duty: Duty, against: Option<u64>) -> Task {
    Task {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        duty,
        summary: "work".to_owned(),
        post: None,
        artifact: None,
        against,
    }
}

#[test]
fn unhealthyreuse() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        for name in ["dual", "dual2"] {
            s.define(Spec {
                name: name.to_owned(),
                summary: "two".to_owned(),
                tier: Some(Tier::Standard),
                supply: vec![
                    cand(Vendor::Agy, "m1", true),
                    cand(Vendor::Codex, "m2", true),
                ],
                charter: None,
                policy: Some(Policy::Autonomous),
            })?;
        }
        s.create(
            "f1",
            "reuse",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ba = s.bind(assign("f1", "author", "wa", "dual"))?;
        let bv = s.bind(assign("f1", "verifier", "wv", "dual"))?;
        assert_eq!(
            (ba.snapshot.vendor, bv.snapshot.vendor),
            (Vendor::Agy, Vendor::Codex)
        );
        assert_eq!(
            s.bind(assign("f1", "verifier", "wv", "dual2"))
                .expect_err("different template")
                .class,
            Class::Conflict
        );

        s.health("dual", Vendor::Codex, false)?;
        let eidem = s
            .bind(assign("f1", "verifier", "wv", "dual2"))
            .expect_err("unhealthy original");
        assert_eq!(eidem.class, Class::Policy);

        let ob = s.assign(task("f1", "author", Duty::Implement, None))?;
        s.submit(Submit {
            obligation: ob.id,
            binding: ba.id,
            artifact: "art:1".to_owned(),
            post: None,
        })?;
        let ev = s
            .assign(task("f1", "verifier", Duty::Verify, Some(ob.id)))
            .expect_err("unhealthy verify assign");
        assert_eq!(ev.class, Class::Policy);

        s.health("dual", Vendor::Codex, true)?;
        s.create(
            "f2",
            "judge",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )?;
        let ba2 = s.bind(assign("f2", "author", "wa2", "dual"))?;
        let bv2 = s.bind(assign("f2", "verifier", "wv2", "dual"))?;
        let ob2 = s.assign(task("f2", "author", Duty::Implement, None))?;
        s.submit(Submit {
            obligation: ob2.id,
            binding: ba2.id,
            artifact: "art:2".to_owned(),
            post: None,
        })?;
        let vo = s.assign(task("f2", "verifier", Duty::Verify, Some(ob2.id)))?;
        s.health("dual", Vendor::Codex, false)?;
        let ef = s
            .flight("f2", "verifier", (bv2.id, vo.id))
            .expect_err("unhealthy verify flight");
        assert_eq!(ef.class, Class::Policy);
        assert!(
            s.inspect("f2")?
                .seats
                .into_iter()
                .find(|x| x.seat == "verifier")
                .and_then(|x| x.active)
                .expect("active")
                .outstanding
                .is_empty()
        );
        let ej = s
            .judge(Review {
                obligation: vo.id,
                binding: Some(bv2.id),
                approved: true,
                detail: "ok".to_owned(),
                repair: None,
            })
            .expect_err("unhealthy verify judge");
        assert_eq!(ej.class, Class::Policy);
        Ok(())
    })
    .expect("unhealthyreuse");
}

fn preset(tier: Option<Tier>, charter: Option<&str>, supply: Vec<Candidate>) -> Spec {
    Spec {
        name: "dual".to_owned(),
        summary: String::new(),
        tier,
        supply,
        policy: None,
        charter: charter.map(str::to_owned),
    }
}

#[test]
fn charters() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let missing = s
            .define(preset(None, Some("shared"), vec![]))
            .expect_err("new template needs supply");
        assert_eq!(missing.class, Class::Input);
        let pool = vec![
            cand(Vendor::Agy, "m1", true),
            cand(Vendor::Codex, "m2", true),
        ];
        s.define(preset(None, Some(" shared "), pool.clone()))?;
        let missing = s
            .define(preset(Some(Tier::Heavy), Some("heavy"), vec![]))
            .expect_err("new tier needs supply");
        assert_eq!(missing.class, Class::Input);
        s.define(preset(Some(Tier::Heavy), Some(" heavy "), pool.clone()))?;
        s.create(
            "f",
            "ship",
            vec![("author".to_owned(), "author".to_owned())],
        )?;
        let std = s.bind(assign("f", "author", "worker", "dual"))?;
        assert_eq!(std.snapshot.charter.as_deref(), Some("shared"));
        let before = s.ledger().templates["dual"].clone();
        let mut spec = preset(Some(Tier::Standard), Some(" standard "), vec![]);
        spec.summary = "route work".to_owned();
        spec.policy = Some(Policy::Inherit);
        let tpl = s.define(spec)?;
        assert_eq!(tpl.summary, "route work");
        assert_eq!(tpl.policy, Policy::Inherit);
        assert_eq!((&tpl.supply, &tpl.tiers), (&before.supply, &before.tiers));
        assert_eq!(
            (&tpl.cursor, &tpl.cursors),
            (&before.cursor, &before.cursors)
        );

        let tpl = s.define(preset(Some(Tier::Standard), None, pool))?;
        assert_eq!(
            tpl.charter(Tier::Standard).as_deref(),
            Some("shared\n\nstandard")
        );
        assert_eq!(tpl.charter(Tier::Heavy).as_deref(), Some("shared\n\nheavy"));
        let tpl = s.define(preset(Some(Tier::Standard), Some(" "), vec![]))?;
        assert!(!tpl.charters.contains_key(&Tier::Standard));
        assert_eq!(tpl.charter(Tier::Standard).as_deref(), Some("shared"));
        let tpl = s.define(preset(None, Some(" "), vec![]))?;
        assert_eq!(tpl.charter(Tier::Standard), None);
        assert_eq!(tpl.charter(Tier::Heavy).as_deref(), Some("heavy"));
        assert_eq!(
            s.bind(assign("f", "author", "worker", "dual"))?
                .snapshot
                .charter,
            std.snapshot.charter
        );
        Ok(())
    })
    .expect("charters");
}

fn draft(form: &str, key: &str, binding: Option<u64>, body: &str) -> Draft {
    let (author, mentions) = if binding.is_some() {
        ("author", Vec::new())
    } else {
        ("coordinator", vec!["author".to_owned()])
    };
    Draft {
        formation: form.to_owned(),
        author: author.to_owned(),
        binding,
        key: key.to_owned(),
        body: body.to_owned(),
        mentions,
        reply: binding.is_none(),
    }
}

fn answer(s: &mut Store, binding: u64, id: u64, body: &str) -> Outcome<Post> {
    let item = s.submit(Submit {
        obligation: id,
        binding,
        artifact: body.to_owned(),
        post: None,
    })?;
    s.lookup("f", &item.post.expect("answer sequence").to_string())
}

#[test]
fn answers() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        s.define(preset(None, None, vec![cand(Vendor::Agy, "m", true)]))?;
        s.create("f", "answer", vec![("author".into(), "author".into())])?;
        s.create("other", "overlap", vec![("author".into(), "author".into())])?;
        let binding = s.bind(assign("f", "author", "worker", "dual"))?.id;
        s.bind(assign("other", "author", "other", "dual"))?;
        s.publish(draft("f", "first", None, "Q1"))?;
        s.publish(draft("f", "second", None, "Q2"))?;
        let waiting = s.inspect("f")?.waiting;
        assert_eq!(waiting.len(), 2);
        let one = answer(s, binding, waiting[0].id, "answer 1")?;
        let two = answer(s, binding, waiting[1].id, "answer 2")?;
        assert_ne!(one.sequence, two.sequence);
        assert_eq!(one.body, "answer 1");
        assert_eq!(two.body, "answer 2");

        for case in ["progress", "obligation", "question"] {
            let question = s.publish(draft("f", case, None, "what now?"))?;
            let id = s.inspect("f")?.waiting[0].id;
            let generated = format!("ob-{id}-reply");
            let key = match case {
                "progress" => "progress-1".to_owned(),
                "obligation" => generated.clone(),
                _ => format!("reply-{}-author", question.sequence),
            };
            let manual = s.publish(draft("f", &key, Some(binding), "manual post"))?;
            for next in s.inspect("other")?.sequence..manual.sequence {
                s.publish(draft("other", &next.to_string(), None, "overlap"))?;
            }
            let post = answer(s, binding, id, "answer 1")?;
            if case == "progress" {
                assert_eq!(post.sequence, manual.sequence + 1);
                assert_eq!(post.key, generated);
                assert_eq!(post.body, "answer 1");
                assert_eq!(post.mentions, vec!["coordinator"]);
            } else {
                assert_eq!(post, manual);
            }
            assert_eq!(post.binding, Some(binding));
            assert_eq!(post.author, "author");
            assert!(!post.reply);
            assert_eq!(s.inspect("f")?.sequence, post.sequence);
        }
        Ok(())
    })
    .expect("answers");
}
