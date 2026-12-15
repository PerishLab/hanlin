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
