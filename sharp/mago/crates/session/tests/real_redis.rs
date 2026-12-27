//! A real Redis from conda-forge, installed and started as a project's session does it.

use std::io::Read;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::TcpStream;
use std::time::Duration;
use std::time::Instant;

use mago_database::project::this_platform;
use mago_session::Session;
use mago_session::redis::Redis;

/// What the server at `port` answers to `command`, sent after the password, once the answer holds `until`.
fn ask(port: u16, command: &str, until: &str) -> String {
    let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    connection.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    connection.write_all(format!("AUTH secret\r\n{command}\r\n").as_bytes()).unwrap();
    let mut answer = String::new();
    let mut read = [0; 256];
    while !answer.contains(until) {
        let count = connection.read(&mut read).unwrap();
        assert_ne!(count, 0, "Redis closed the connection after {answer:?}");
        answer.push_str(&String::from_utf8_lossy(&read[..count]));
    }

    answer
}

#[test]
fn redis_from_conda_forge_keeps_its_keys_through_a_stop_and_a_new_session() {
    let folder = tempfile::tempdir().unwrap();
    let cache = folder.path().join("cache");
    let programs = folder.path().join("programs");
    let platform = this_platform();
    let channel = "https://conda.anaconda.org/conda-forge";
    let picked = mago_conda::pick(channel, platform, &["redis-server"], &cache).unwrap();
    mago_conda::install(&picked, platform, &programs, &cache).unwrap();
    let data = folder.path().join(".data/redis");
    let server = || Redis::new(programs.clone(), data.clone(), "secret".to_owned());
    let first = Session::new(Instant::now);
    let port = first.listen(server()).unwrap();

    ask(port, "SET kept yes", "+OK\r\n+OK");
    // The session counts a connection out on a thread of its own, after its client has left.
    let deadline = Instant::now() + Duration::from_secs(30);
    while first.open_connections() > 0 {
        assert!(Instant::now() < deadline, "the session still holds a closed connection");
        std::thread::yield_now();
    }
    assert!(first.stop_idle(Duration::ZERO));
    ask(port, "GET kept", "yes");
    // A session that takes over uses the server that still runs, and doesn't start a second one on its data.
    let second = Session::new(Instant::now);
    let taken = second.listen(server()).unwrap();
    ask(taken, "SET shared once", "+OK\r\n+OK");
    ask(port, "GET shared", "once");

    std::fs::remove_dir_all(folder.path().join(".data")).unwrap();
    second.stop_idle(Duration::ZERO);

    let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    connection.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    // The first session's proxy finds no server to pass this to once its data folder is gone.
    let _ = connection.write_all(b"PING\r\n");
    let mut answer = Vec::new();
    let _ = connection.read_to_end(&mut answer);
    assert!(!String::from_utf8_lossy(&answer).contains("kept"));
    first.stop_idle(Duration::ZERO);
}
