use super::*;

#[test]
fn watermark() {
    let (env, _) = resumed("drop");
    let view = env.ok("status --formation f");
    let caller = &view["caller"];
    assert_eq!(
        caller["held"]["event"],
        view["reviews"][0]["timing"]["notice"]
    );
    assert!(
        caller["held"]["reason"]
            .as_str()
            .unwrap()
            .contains("unknown:")
    );
    assert_eq!(caller["cursor"], 0);
    assert_eq!(view["reviews"][0]["state"], "submitted");
    assert_eq!(count(&env.hub.entries(), "turn/start"), 2);
}
