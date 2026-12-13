use super::fixture::{WORKER, closed};
use super::{Env, STATUS, until};
use serde_json::{Value, json};
use std::fs;
use std::process::{Command, Stdio};

const COMMISSION: &str = "--no-serve --no-origin --caller none";

#[test]
fn creation() {
    let env = Env::new("observer-selection", true);
    assert_eq!(env.run("template observer show"), Value::Null);
    env.run("formation create --id legacy --goal work --seat author:author --caller none");
    env.edit(|ledger| {
        ledger["formations"]["legacy"]
            .as_object_mut()
            .unwrap()
            .remove("observer");
    });
    assert_eq!(env.run("template observer set --name solo"), "solo");
    let raw = fs::read(env.p("state/ledger.json")).unwrap();
    assert_eq!(env.run("template observer show"), "solo");
    assert_eq!(fs::read(env.p("state/ledger.json")).unwrap(), raw);

    let created =
        env.run("formation create --id deployed --goal work --seat author:author --caller none");
    let deployment = json!({"name": "solo", "source": "deployment"});
    assert_eq!(created["observer"]["template"], deployment);
    let created = env.run("formation create --id manual --goal work --seat author:author --caller none --observer-template alternate");
    let explicit = json!({"name": "alternate", "source": "formation"});
    assert_eq!(created["observer"]["template"], explicit);

    let view = env.commission("deployed", "solo", "");
    assert_eq!(view["observer_template"], deployment);
    assert_eq!(
        env.commission("inherited", "solo", "")["observer_template"],
        deployment
    );
    let view = env.commission("watch", "solo", "--observer-template alternate");
    assert_eq!(view["observer_template"], explicit);
    env.run("template observer set --name changed");
    assert_eq!(
        env.commission("legacy", "solo", "")["observer_template"],
        Value::Null
    );
    assert_eq!(
        env.commission("watch", "solo", "")["observer_template"],
        explicit
    );
    assert_eq!(
        env.commission("deployed", "solo", "--observer-template solo")["observer_template"],
        deployment
    );

    assert_eq!(env.run("template observer clear"), Value::Null);
    assert_eq!(env.run("template observer show"), Value::Null);
    assert_eq!(env.run(STATUS)["observer_template"], explicit);
    assert_eq!(
        env.commission("fresh", "solo", "")["observer_template"],
        Value::Null
    );

    let raw = fs::read(env.p("state/ledger.json")).unwrap();
    for (id, option) in [
        ("watch", "--observer-template solo"),
        ("legacy", "--observer-template solo"),
        ("fresh", "--no-observer --observer-template solo"),
    ] {
        let out = env
            .comm(id, "author", "solo", &format!("{COMMISSION} {option}"))
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(fs::read(env.p("state/ledger.json")).unwrap(), raw);
    }
}

#[test]
fn disabled() {
    let env = Env::new("observer-disabled", true);
    env.run("template observer set --name solo");
    let created = env.run(
        "formation create --id manual --goal work --seat author:author --caller none --no-observer",
    );
    assert_eq!(created["observer"]["enabled"], false);
    assert!(created["observer"].get("template").is_none());

    env.settle("watch", "solo", "--no-observer");
    for id in ["manual", "watch"] {
        let view = env.run(&format!("status --formation {id}"));
        assert!(view.get("observer_template").is_none());
        assert_eq!(env.close(id)["observer"]["review"]["outcome"], "disabled");
    }
    assert!(!env.p("boots").exists());
    assert_eq!(env.run("template observer show"), "solo");
}

#[test]
fn permission() {
    let env = Env::new("observer-permission", true);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    env.run("template set --name custom --supply agy:reporter --policy autonomous");
    env.settle("watch", "solo", "--observer-template custom");

    let receipt = closed(env.launch("permission"));
    let review = &receipt["observer"]["review"];
    assert_eq!(review["outcome"], "completed_without_findings", "{review}");
    assert_eq!(env.requests(), 1);
    assert_eq!(snapshot(&receipt)["policy"], "autonomous");
}

#[test]
fn denied() {
    let env = Env::new("observer-denied", true);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    env.run("template set --name custom --supply agy:reporter --policy inherit");
    env.settle("watch", "solo", "--observer-template custom");

    let receipt = closed(env.launch("permission"));
    let review = &receipt["observer"]["review"];
    assert_eq!(review["outcome"], "failed", "{review}");
    assert!(
        review["detail"]
            .as_str()
            .unwrap()
            .contains("session/request_permission rejected under inherit policy")
    );
    assert_eq!(env.run(STATUS)["close_review"], *review);
    assert_eq!(env.requests(), 0);
    assert_eq!(snapshot(&receipt)["policy"], "inherit");
}

#[test]
fn rotation() {
    let env = Env::new("observer-rotation", false);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    env.run("template set --name shared --supply agy:old --supply agy:older --supply agy:oldest");
    env.settle("legacy", "shared", "");
    for id in ["watch", "second", "third"] {
        env.settle(id, "shared", "--observer-template shared");
    }
    env.run("template set --name shared --supply agy:one --supply agy:two --supply agy:three --policy autonomous --charter business --env BUSINESS=only");

    let first = env.launch("hold");
    until(|| env.requests() == 1, 6);
    let second = env.launch("hold");
    assert_eq!(env.run(STATUS)["close_review"]["outcome"], "sending");
    fs::write(env.p("release"), "").unwrap();
    let receipt = closed(first);
    assert_eq!(closed(second), receipt);
    assert_eq!(env.requests(), 1);
    let review = &receipt["observer"]["review"];
    assert_eq!(review["outcome"], "completed_with_findings");
    assert!(review["receipt"]["received_at"].is_number());
    let binding = snapshot(&receipt);
    assert_eq!(binding["template"], "shared");
    assert_eq!(binding["model"], "one");
    assert_eq!(binding["tier"], "standard");
    assert_eq!(binding["policy"], "autonomous");
    assert!(binding["charter"].is_null());
    assert!(binding["env"].is_null());

    assert_eq!(snapshot(&env.close("second"))["model"], "two");
    assert_eq!(snapshot(&env.close("third"))["model"], "three");
    assert_eq!(snapshot(&env.close("legacy"))["model"], "two");
    let definitions = env.run("template list");
    assert_eq!(definitions[0]["cursors"]["standard"], 1);
    assert_eq!(definitions[0]["observer_cursors"]["standard"], 0);
    assert_eq!(env.requests(), 4);
}

#[test]
fn unavailable() {
    let env = Env::new("observer-unavailable", true);
    fs::write(env.p("agy.py"), WORKER).unwrap();
    env.run("template set --name custom --supply agy:reporter");
    env.settle("removed", "solo", "--observer-template custom");
    env.run("template remove --name custom");
    let missing = env.close("removed");
    env.failed(&missing, "removed", "unknown template: custom");

    env.run("template set --name custom --tier light --supply agy:reporter");
    env.settle("tierless", "solo", "--observer-template custom");
    let tierless = env.close("tierless");
    env.failed(&tierless, "tierless", "tier standard not configured");

    env.run("template set --name custom --supply agy:reporter");
    env.run("template observer set --name custom");
    env.settle("unhealthy", "solo", "");
    env.run("template health --name custom --vendor agy --healthy false");
    let unhealthy = env.close("unhealthy");
    env.failed(&unhealthy, "unhealthy", "no healthy candidate");
    assert!(!env.p("boots").exists());
    assert_eq!(env.requests(), 0);
}

fn snapshot(receipt: &Value) -> &Value {
    &receipt["seats"]["observer"]["history"][0]["snapshot"]
}

impl Env {
    fn commission(&self, id: &str, template: &str, options: &str) -> Value {
        self.ok(&mut self.comm(id, "author", template, &format!("{COMMISSION} {options}")))
    }

    fn settle(&self, id: &str, template: &str, options: &str) {
        let view = self.commission(id, template, options);
        let obligation = view["waiting"][0]["id"].as_u64().unwrap();
        let binding = self.run(&format!("seat bind --formation {id} --seat author --worker fixture --cwd CWD --template {template} --tier standard"))["id"].as_u64().unwrap();
        self.approve(obligation, Some(binding));
        self.edit(|ledger| {
            let end = ledger["formations"][id]["business_settled_at"]
                .as_u64()
                .unwrap();
            ledger["obligations"][obligation.to_string()]["created"] = (end - 600_001).into();
        });
    }

    fn close(&self, id: &str) -> Value {
        let mut cmd: Command = self.mock(&format!("formation close --id {id}"), "silent");
        closed(
            cmd.stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }

    fn failed(&self, receipt: &Value, id: &str, reason: &str) {
        assert_eq!(receipt["status"], "closed");
        let review = &receipt["observer"]["review"];
        assert_eq!(review["outcome"], "failed");
        assert!(review["binding"].is_null());
        assert!(review["detail"].as_str().unwrap().contains(reason));
        assert_eq!(
            self.run(&format!("status --formation {id}"))["close_review"],
            review.clone()
        );
    }
}
