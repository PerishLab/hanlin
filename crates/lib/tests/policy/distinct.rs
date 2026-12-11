use hanlin::engine::Request;
use hanlin::model::{Candidate, Tier, Vendor, lineage};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::tempdir;

fn cand(vendor: Vendor, model: &str) -> Candidate {
    Candidate {
        vendor,
        model: model.to_owned(),
        effort: None,
        healthy: true,
    }
}

fn req(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
        formation: form.to_owned(),
        seat: seat.to_owned(),
        worker: worker.to_owned(),
        role: None,
        template: tpl.to_owned(),
        tier: Some(Tier::Standard),
        pin: None,
        entry: "resident".to_owned(),
        confirmed: None,
        session: None,
        cwd: None,
        distinct: true,
    }
}

fn setup(store: &mut Store, tpl: &str, supply: Vec<Candidate>) {
    store
        .define(Spec {
            name: tpl.to_owned(),
            summary: "test".to_owned(),
            tier: Some(Tier::Standard),
            charter: None,
            supply,
            policy: None,
        })
        .expect("define");
    store
        .create(
            tpl,
            "goal",
            vec![
                ("author".to_owned(), "author".to_owned()),
                ("verifier".to_owned(), "verifier".to_owned()),
            ],
        )
        .expect("create");
    store.setdistinct(tpl, true).expect("distinct");
}

#[test]
fn aliases() {
    assert_eq!(lineage(Vendor::Santi, "teamo/mimo/execution"), "mimo");
    assert_eq!(
        lineage(Vendor::Santi, "teamo/deepseek/code.review"),
        "deepseek"
    );
    assert_eq!(lineage(Vendor::Santi, "teamo/openai/execution"), "gpt");
    assert_eq!(lineage(Vendor::Santi, "teamo/o3/execution"), "gpt");
    assert_eq!(lineage(Vendor::Santi, "teamo/google/execution"), "gemini");
    assert_eq!(
        lineage(Vendor::Santi, "teamo/anthropic/execution"),
        "claude"
    );
    assert_eq!(lineage(Vendor::Santi, "teamo/xai/execution"), "grok");
    assert_eq!(lineage(Vendor::Santi, "teamo/moonshot/execution"), "kimi");
    assert_eq!(lineage(Vendor::Santi, "teamo/zhipu/execution"), "glm");
    assert_eq!(lineage(Vendor::Codex, "gpt-6.2-sol"), "gpt");
    assert_eq!(lineage(Vendor::Claude, "claude-4-sonnet"), "claude");
    assert_eq!(lineage(Vendor::Grok, "grok-4.6"), "grok");
    assert_eq!(lineage(Vendor::Agy, "gemini-4-neon-medium"), "gemini");
    assert_eq!(lineage(Vendor::Agy, "claude-4-sonnet"), "claude");
    assert_eq!(lineage(Vendor::Agy, "gpt-5"), "gpt");
    assert_eq!(lineage(Vendor::Agy, "m1"), "agy");
}

#[test]
fn families() {
    let dir = tempdir().expect("dir");
    Store::mutate(dir.path(), |s| {
        for (name, second) in [
            ("deepseek", "teamo/deepseek/execution"),
            ("kimi", "teamo/kimi/execution"),
        ] {
            setup(
                s,
                name,
                vec![
                    cand(Vendor::Santi, "teamo/mimo/execution"),
                    cand(Vendor::Santi, second),
                ],
            );
            let author = s.bind(req(name, "author", "wa", name))?;
            let verifier = s.bind(req(name, "verifier", "wv", name))?;
            assert_eq!(author.snapshot.vendor, Vendor::Santi);
            assert_eq!(verifier.snapshot.vendor, Vendor::Santi);
            assert_eq!(author.snapshot.entry, "santi-http");
            assert_ne!(author.snapshot.lineage(), verifier.snapshot.lineage());
            assert_eq!(author.snapshot.model, "teamo/mimo/execution");
            assert_eq!(verifier.snapshot.model, second);
        }
        Ok(())
    })
    .expect("families");
}

#[test]
fn rejects() {
    let dir = tempdir().expect("dir");
    let cases = [
        (
            "same-santi",
            cand(Vendor::Santi, "teamo/mimo/execution"),
            cand(Vendor::Santi, "other/mimo/review"),
        ),
        (
            "gpt-cross",
            cand(Vendor::Santi, "teamo/gpt/execution"),
            cand(Vendor::Codex, "gpt-6.2-sol"),
        ),
        (
            "gemini-cross",
            cand(Vendor::Santi, "teamo/gemini/execution"),
            cand(Vendor::Agy, "gemini-4-neon-medium"),
        ),
        (
            "claude-agy",
            cand(Vendor::Santi, "teamo/claude/execution"),
            cand(Vendor::Agy, "claude-4-sonnet"),
        ),
        (
            "claude-direct",
            cand(Vendor::Santi, "teamo/claude/execution"),
            cand(Vendor::Claude, "claude-4-sonnet"),
        ),
        (
            "grok-cross",
            cand(Vendor::Santi, "teamo/grok/execution"),
            cand(Vendor::Grok, "grok-4.6"),
        ),
    ];
    Store::mutate(dir.path(), |s| {
        for (name, first, second) in cases {
            setup(s, name, vec![first, second]);
            let err = s
                .bind(req(name, "author", "wa", name))
                .expect_err("homologous pair must fail under distinct");
            assert!(
                err.detail.contains("no distinct-vendor healthy candidate"),
                "{name}: {}",
                err.detail
            );
        }
        Ok(())
    })
    .expect("rejects");
}

#[test]
fn pinned() {
    let dir = tempdir().expect("dir");
    Store::mutate(dir.path(), |s| {
        setup(
            s,
            "pin",
            vec![
                cand(Vendor::Santi, "teamo/mimo/execution"),
                cand(Vendor::Santi, "other/mimo/review"),
                cand(Vendor::Santi, "teamo/deepseek/execution"),
            ],
        );
        let mut a = req("pin", "author", "wa", "pin");
        a.pin = Some((Vendor::Santi, "teamo/mimo/execution".to_owned(), None));
        s.bind(a)?;
        let mut bad = req("pin", "verifier", "wv", "pin");
        bad.pin = Some((Vendor::Santi, "other/mimo/review".to_owned(), None));
        assert!(s.bind(bad).is_err());
        let mut ok = req("pin", "verifier", "wv", "pin");
        ok.pin = Some((Vendor::Santi, "teamo/deepseek/execution".to_owned(), None));
        let bound = s.bind(ok)?;
        assert_eq!(bound.snapshot.lineage(), "deepseek");
        Ok(())
    })
    .expect("pinned");
}
