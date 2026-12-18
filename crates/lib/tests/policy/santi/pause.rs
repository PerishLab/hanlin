use super::{connect, drain};
use crate::server::{Mode, Script, Server};
use hanlin::adaptor::Event;
use tempfile::tempdir;

#[test]
fn continuation() {
    let srv = Server::start(Mode::Chain(Script::send()));
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("go").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Completed(Some(usage))) if usage.input == Some(30)),
        "{events:?}"
    );
}

#[test]
fn orphan() {
    let srv = Server::start(Mode::Chain(Script::orphan()));
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("go").expect("send");
    let events = drain(&mut sess);
    sess.shutdown();
    assert!(
        matches!(events.last(), Some(Event::Failed(detail)) if detail.contains("spawned no continuation")),
        "{events:?}"
    );
    assert!(
        srv.calls()
            .iter()
            .any(|c| c.method == "POST" && c.path == "/api/v1/turns/turn-99/stop"),
        "{:?}",
        srv.calls()
    );
}

#[test]
fn early() {
    for mode in [Mode::Blank, Mode::Ambiguous] {
        let srv = Server::start(mode);
        let dir = tempdir().expect("dir");
        let mut sess = connect(&srv, &dir);
        sess.send("go").expect("send");
        let events = drain(&mut sess);
        assert!(
            matches!(events.last(), Some(Event::Unknown(_))),
            "{events:?}"
        );
        sess.shutdown();
        let calls = srv.calls();
        assert_eq!(
            calls.iter().filter(|c| c.path.ends_with("/send")).count(),
            1,
            "{calls:?}"
        );
        assert!(
            calls.iter().any(|c| c.path.ends_with("/activity")),
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.method == "POST" && c.path == "/api/v1/turns/turn-1/stop"),
            "{calls:?}"
        );
    }
}

fn check(script: Script, count: usize) -> Event {
    let srv = Server::start(Mode::Chain(script));
    let dir = tempdir().expect("dir");
    let mut sess = connect(&srv, &dir);
    sess.send("go").expect("send");
    let mut events = drain(&mut sess);
    sess.shutdown();
    let calls = srv.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.path.ends_with("/runtime"))
            .count(),
        count
    );
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.path.ends_with("/send"))
            .count(),
        1
    );
    assert!(!calls.iter().any(|call| call.path.ends_with("/stop")));
    events.pop().expect("terminal event")
}

fn total(script: Script, count: usize, expected: u64) {
    let event = check(script, count);
    assert!(
        matches!(&event, Event::Completed(Some(usage)) if usage.total == Some(expected)),
        "{event:?}"
    );
}

#[test]
fn delayed() {
    for delay in 0..=2 {
        total(
            Script::delayed(delay, "round_handoff", "completed"),
            delay + 2,
            36,
        );
    }
    total(Script::delayed(2, "execution_pause", "completed"), 4, 36);
    total(Script::delayed(2, "soul_memory_pause", "completed"), 4, 24);
}

#[test]
fn failed() {
    for delay in 1..=2 {
        let event = check(
            Script::delayed(delay, "execution_pause", "failed"),
            delay + 1,
        );
        assert!(
            matches!(&event, Event::Failed(reason) if reason.contains("successor failed")),
            "{event:?}"
        );
    }
}

#[test]
fn order() {
    total(Script::split(), 3, 36);
    total(Script::stale(), 5, 36);
}

#[test]
fn input() {
    total(Script::unrelated(), 1, 12);
    let event = check(Script::absorbed(), 2);
    assert!(
        matches!(&event, Event::Unknown(reason) if reason.contains("mixed inbox")),
        "{event:?}"
    );
    let event = check(Script::mixed(), 1);
    assert!(
        matches!(&event, Event::Unknown(reason) if reason.contains("mixed inbox")),
        "{event:?}"
    );
}

#[test]
fn missing() {
    let event = check(Script::missing(), 16);
    assert!(
        matches!(&event, Event::Unknown(reason) if reason.contains("turn-1") && reason.contains("final round")),
        "{event:?}"
    );
}
