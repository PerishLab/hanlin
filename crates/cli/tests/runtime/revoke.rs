use super::{Env, ledger};
use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn reaps() {
    let env = Env::new("revoke");
    env.template("solo", &["agy:gemini-4-argon-medium"]);
    env.run("formation|create|--id|reap|--goal|work|--seat|author:author");
    let task =
        env.run("obligation|assign|--formation|reap|--seat|author|--duty|decide|--summary|work");
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let mut daemon = env
        .cmd("serve|--formation|reap|--cwd|CWD|--template|solo|--idle|30")
        .env(
            "HANLIN_MOCK_SOCKET",
            listener.local_addr().expect("address").to_string(),
        )
        .stdout(Stdio::null())
        .spawn()
        .expect("serve");
    let mut peer = ready(&listener);
    let view = env.run("status|--formation|reap");
    let binding = &view["seats"][0]["active"]["id"];
    let id = &task["id"];
    let settled = env.run(&format!(
        "obligation|submit|--obligation|{id}|--binding|{binding}|--artifact|done"
    ));
    assert_eq!(settled["state"], "submitted");
    env.run("seat|revoke|--formation|reap|--seat|author");
    match peer.read(&mut [0]) {
        Ok(0) => {}
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        result => panic!("worker socket after revoke: {result:?}"),
    }
    assert!(daemon.try_wait().expect("serve status").is_none());
    let book = ledger(&env.home);
    assert!(book["formations"]["reap"]["seats"]["author"]["current"].is_null());
    env.run("formation|close|--id|reap");
    assert!(daemon.wait().expect("serve exit").success());
}

fn ready(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).expect("nonblocking");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut peer = loop {
        match listener.accept() {
            Ok((peer, _)) => break peer,
            Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => panic!("worker never connected: {err}"),
        }
    };
    peer.set_nonblocking(false).expect("blocking");
    peer.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    let mut marker = [0];
    peer.read_exact(&mut marker).expect("ready marker");
    assert_eq!(&marker, b"1");
    peer
}
