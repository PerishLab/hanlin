use hanlin::store::Store;
use tempfile::tempdir;

#[test]
fn upgrade() {
    let dir = tempdir().expect("tempdir");
    let raw = r#"{
        "version": 1,
        "revision": 7,
        "counter": 10,
        "observer_template": "default-observer",
        "templates": {
            "craft": {
                "name": "craft",
                "summary": "s",
                "supply": [],
                "cursor": 0,
                "tiers": {},
                "cursors": {},
                "observer_cursors": { "standard": 1 },
                "policy": "autonomous",
                "charter": "",
                "charters": {}
            }
        },
        "formations": {
            "legacy": {
                "id": "legacy",
                "goal": "ship",
                "status": "closed",
                "sequence": 1,
                "seats": {
                    "observer": {
                        "name": "observer",
                        "role": "observer",
                        "current": null,
                        "history": []
                    }
                },
                "observer": {
                    "enabled": true,
                    "tier": "standard",
                    "after_secs": 600,
                    "template": { "name": "craft", "source": "deployment" },
                    "review": {
                        "id": 9,
                        "outcome": "completed_without_findings",
                        "business_elapsed_ms": 1200,
                        "deadline": null,
                        "binding": 4,
                        "post": null,
                        "detail": null
                    }
                }
            }
        },
        "posts": [
            {
                "id": 1,
                "formation": "legacy",
                "sequence": 1,
                "author": "observer",
                "binding": 4,
                "key": "review-9",
                "body": "ok",
                "mentions": ["coordinator"],
                "close_review": { "id": 9, "outcome": "completed_with_findings" }
            }
        ],
        "cursors": {},
        "obligations": {},
        "observations": []
    }"#;
    std::fs::write(dir.path().join("ledger.json"), raw).expect("write fixture");
    let store = Store::read(dir.path()).expect("deserialize legacy ledger");
    assert_eq!(store.ledger().revision, 7);
    assert!(store.ledger().formations.contains_key("legacy"));
    assert_eq!(store.ledger().posts.len(), 1);
}
