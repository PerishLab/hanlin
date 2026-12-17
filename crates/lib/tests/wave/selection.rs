use hanlin::engine::Request;
use hanlin::error::Class;
use hanlin::model::{Candidate, Policy, Tier, Vendor};
use hanlin::store::Store;
use hanlin::template::Spec;
use tempfile::tempdir;

#[rustfmt::skip]
fn cand(vendor: Vendor, model: &str, healthy: bool) -> Candidate {
    Candidate { vendor, model: model.to_owned(), effort: None, healthy }
}
#[rustfmt::skip]
fn req(form: &str, seat: &str, worker: &str, tpl: &str) -> Request {
    Request {
        formation: form.to_owned(), seat: seat.to_owned(), worker: worker.to_owned(), role: None,
        template: tpl.to_owned(), tier: None, pin: None, entry: "resident".to_owned(),
        confirmed: None, session: None, cwd: None, distinct: false,
    }
}
#[rustfmt::skip]
fn triad() -> Vec<(String, String)> {
    vec![
        ("a1".to_owned(), "author".to_owned()), ("a2".to_owned(), "author".to_owned()),
        ("verifier".to_owned(), "verifier".to_owned()),
    ]
}
#[rustfmt::skip]
fn pool(store: &mut Store, name: &str, supply: Vec<Candidate>) {
    store.define(Spec {
        name: name.to_owned(), summary: "t".to_owned(), tier: Some(Tier::Standard),
        supply, charter: None, policy: Some(Policy::Autonomous),
    }).expect("pool");
}
#[rustfmt::skip]
fn trio(s: &mut Store, form: &str, tpl: &str) -> (Vendor, Vendor, Vendor) {
    s.setdistinct(form, true).expect("distinct");
    (
        s.bind(req(form, "a1", "w1", tpl)).expect("a1").snapshot.vendor,
        s.bind(req(form, "a2", "w2", tpl)).expect("a2").snapshot.vendor,
        s.bind(req(form, "verifier", "wv", tpl)).expect("v").snapshot.vendor,
    )
}
#[test]
#[rustfmt::skip]
fn reservation() {
    let dir = tempdir().expect("tempdir");
    Store::mutate(dir.path(), |s| {
        let dual = vec![cand(Vendor::Agy, "m1", true), cand(Vendor::Codex, "m2", true)];
        let three = vec![cand(Vendor::Agy, "m1", true), cand(Vendor::Codex, "m2", true), cand(Vendor::Grok, "m3", true)];
        pool(s, "dual", dual);
        s.create("f1", "g", triad())?;
        assert_eq!(trio(s, "f1", "dual"), (Vendor::Agy, Vendor::Agy, Vendor::Codex));
        let report = s.supply("f1")?;
        let second = report.bindings[1].selection.as_ref().expect("second author");
        assert_eq!(second.eligible, 1);
        assert_eq!(second.excluded[&hanlin::model::Exclusion::Verifier], 1);
        let review = report.bindings[2].selection.as_ref().expect("verifier");
        assert!(review.distinct);
        assert_eq!(review.excluded[&hanlin::model::Exclusion::Distinct], 1);
        pool(s, "sick", three.clone());
        s.health("sick", Vendor::Grok, false)?;
        s.create("f2", "g", triad())?;
        assert_eq!(trio(s, "f2", "sick"), (Vendor::Agy, Vendor::Agy, Vendor::Codex));
        pool(s, "full", three);
        s.create("f3", "g", triad())?;
        assert_eq!(trio(s, "f3", "full"), (Vendor::Agy, Vendor::Codex, Vendor::Grok));
        s.create("f4", "g", triad())?;
        s.setdistinct("f4", true)?;
        s.bind(req("f4", "a1", "w0", "dual"))?;
        let mut vp = req("f4", "verifier", "wv", "dual");
        vp.pin = Some((Vendor::Codex, "m2".to_owned(), None));
        s.bind(vp)?;
        assert_eq!(s.bind(req("f4", "a2", "w2", "dual"))?.snapshot.vendor, Vendor::Agy);
        pool(s, "mono", vec![cand(Vendor::Agy, "m1", true)]);
        s.create("fe", "g", vec![("author".to_owned(), "author".to_owned()), ("verifier".to_owned(), "verifier".to_owned())])?;
        s.bind(req("fe", "author", "wa", "mono"))?;
        s.setdistinct("fe", true)?;
        let err = s.bind(req("fe", "verifier", "wv", "mono")).expect_err("mono");
        assert_eq!(err.class, Class::Policy);
        assert!(err.detail.contains("no distinct-vendor healthy candidate"));
        pool(s, "dead", vec![cand(Vendor::Agy, "m1", false)]);
        s.create("fd", "g", vec![("author".to_owned(), "author".to_owned())])?;
        let dead = s.bind(req("fd", "author", "wa", "dead")).expect_err("dead");
        assert_eq!(dead.class, Class::Policy);
        assert!(dead.detail.contains("no healthy candidate in template"));
        Ok(())
    }).expect("reservepick");
}
