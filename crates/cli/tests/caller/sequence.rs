use super::*;
#[test]
fn orderedcursor() {
    let env = Env::new("conv-ord", true);
    env.run("formation create --id f-ord --goal ord --seat alpha:author --caller agy:conv-ord");
    env.run("post --formation f-ord --author alpha --key p1 --body m1 --mention coordinator");
    env.run("post --formation f-ord --author alpha --key p2 --body m2 --mention coordinator");
    env.ok(env.serve("f-ord", "0").env("HANLIN_MOCK_FAIL_TEXT", "m1"));
    assert!(env.events().is_empty());
    let first = env.run("status --formation f-ord");
    assert!(first["caller"]["cursor"] == 0 && has(&first["caller"], "error", "caller boom"));
    env.ok(&mut env.serve("f-ord", "0"));
    let list = env.events();
    assert!(list.len() == 2 && has(&list[0], "body", "m1") && has(&list[1], "body", "m2"));
    let after = env.run("status --formation f-ord");
    assert!(after["caller"]["cursor"] == 2 && after["caller"]["error"].is_null());
}

#[test]
fn staleidle() {
    let env = Env::new("conv-stale", true);
    env.run("formation create --id f-stale --goal s --seat alpha:author --caller agy:conv-stale");
    env.run("obligation assign --formation f-stale --seat alpha --duty implement --summary w");
    env.servefail("f-stale", "0", "initfail", "all");
    assert!(env.servefail("f-stale", "0", "initfail", "all") < Duration::from_secs(2));
    let st = env.run("status --formation f-stale");
    assert!(
        st["unknowns"].as_array().expect("u").len() == 1
            && st["waiting"].as_array().expect("w").len() == 1
    );
    assert!(st["seats"][0]["active"]["lifecycle"] == "stale" && st["caller"]["digest"].is_null());
}
