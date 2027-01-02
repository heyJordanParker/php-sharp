//! A service whose folder was deleted is ended all the same, by what the session that started it remembers.

use std::fs;
use std::net::Ipv4Addr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::time::Duration;
use std::time::Instant;

use mago_session::Server;
use mago_session::service::Definition;
use mago_session::service::Service;

#[test]
fn a_service_whose_folder_was_deleted_is_ended() {
    let folder = tempfile::tempdir().unwrap();
    let service = folder.path().join("service");
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let listens = format!(
        "exec perl -MIO::Socket::INET -e 'my $s = IO::Socket::INET->new(Listen => 8, LocalAddr => q(127.0.0.1:{port})) \
         or die; while (my $c = $s->accept) {{ close $c }}'"
    );
    Definition {
        shell: vec!["sh".to_owned(), "-c".to_owned()],
        line: listens,
        folder: folder.path().to_path_buf(),
        environment: Vec::new(),
        port,
    }
    .write(&service)
    .unwrap();
    let running = Service::new(service.clone());
    running.start().unwrap();
    fs::remove_dir_all(&service).unwrap();

    running.stop();

    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
        assert!(Instant::now() < deadline, "the service whose folder was deleted still listens");
        std::thread::yield_now();
    }
}
