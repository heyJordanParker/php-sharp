//! `Postgres` against stand-ins for `initdb`, `postgres` and `pg_ctl` that record each call and keep the record
//! PostgreSQL keeps.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;

use mago_database::process;
use mago_session::Server;
use mago_session::postgres::Postgres;

const INITDB: &str =
    "#!/bin/sh\necho initdb >> \"$(dirname \"$0\")/../calls\"\nmkdir -p \"$2\"\necho 19 > \"$2/PG_VERSION\"\n";

/// `postgres --single`, which records what it is told.
const POSTGRES: &str = "#!/bin/sh\ncat >> \"$(dirname \"$0\")/../told\"\n";

/// `pg_ctl -D <data> …`, whose last word is what to do.
const PG_CTL: &str = r#"#!/bin/sh
data=$2
for word; do action=$word; done
case $action in
status) test -f "$data/postmaster.pid" ;;
start)
    echo start >> "$(dirname "$0")/../calls"
    echo "$*" > "$(dirname "$0")/../options"
    port=$(echo "$*" | sed 's/.*-p \([0-9]*\).*/\1/')
    printf '1\n%s\n0\n%s\n' "$data" "$port" > "$data/postmaster.pid" ;;
stop)
    echo stop >> "$(dirname "$0")/../calls"
    rm "$data/postmaster.pid" ;;
esac
"#;

fn program(bin: &Path, name: &str, script: &str) {
    let path = bin.join(name);
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn project() -> (tempfile::TempDir, Postgres) {
    let folder = tempfile::tempdir().unwrap();
    let programs = folder.path().join("programs");
    fs::create_dir_all(programs.join("bin")).unwrap();
    for (name, script) in [("initdb", INITDB), ("postgres", POSTGRES), ("pg_ctl", PG_CTL)] {
        program(&programs.join("bin"), name, script);
    }
    let data = folder.path().join(".data/postgresql");

    (folder, Postgres::new(programs, data, "secret".to_owned()))
}

#[test]
fn the_data_is_made_on_the_first_start_and_kept_through_each_stop() {
    let (folder, postgres) = project();

    let address = postgres.start().unwrap();
    let record = fs::read_to_string(folder.path().join(".data/postgresql/postmaster.pid")).unwrap();
    assert_eq!(record.lines().nth(3), Some(address.port().to_string().as_str()));
    postgres.stop();
    postgres.start().unwrap();

    let calls = fs::read_to_string(folder.path().join("programs/calls")).unwrap();
    assert_eq!(calls, "initdb\nstart\nstop\nstart\n");
    let told = fs::read_to_string(folder.path().join("programs/told")).unwrap();
    assert_eq!(told, "ALTER ROLE sharp PASSWORD 'secret';\n", "the copy takes this folder's password");
}

#[test]
fn a_server_that_still_runs_is_taken_over_where_it_listens() {
    let (folder, postgres) = project();
    let first = postgres.start().unwrap();

    let taken = postgres.start().unwrap();

    assert_eq!(taken, first);
    assert_eq!(fs::read_to_string(folder.path().join("programs/calls")).unwrap(), "initdb\nstart\n");
}

#[test]
fn a_server_starts_small_enough_for_many_worktrees_with_what_its_version_has() {
    let started_with = |version: &str| {
        let (folder, postgres) = project();
        postgres.start().unwrap();
        postgres.stop();
        fs::write(folder.path().join(".data/postgresql/PG_VERSION"), version).unwrap();
        postgres.start().unwrap();

        fs::read_to_string(folder.path().join("programs/options")).unwrap()
    };

    for version in ["17", "19"] {
        let options = started_with(version);
        for setting in [
            "max_connections=200",
            "max_locks_per_transaction=256",
            "shared_buffers=16MB",
            "max_wal_senders=0",
            "wal_level=minimal",
            "max_logical_replication_workers=0",
        ] {
            assert!(options.contains(&format!("-c {setting} ")), "{version}: {options}");
        }
        // PostgreSQL 17 has no `io_method`, and refuses to start when given one.
        assert_eq!(options.contains("-c io_method=sync "), version == "19", "{version}: {options}");
    }
}

#[test]
fn a_server_whose_folder_was_deleted_is_still_ended() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join(".data/postgresql");
    let programs = folder.path().join("programs");
    let bin = programs.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mut server = process::spawn(Command::new("sleep").arg("30")).unwrap();
    // A server that records the process above as its own, as a real one records its first process.
    program(&bin, "initdb", INITDB);
    program(&bin, "postgres", POSTGRES);
    program(
        &bin,
        "pg_ctl",
        &format!(
            "#!/bin/sh\n[ \"$3\" = status ] && exit 3\n[ \"$3\" = -l ] && printf '{}\\n' > \"$2/postmaster.pid\"\nexit 0\n",
            server.id()
        ),
    );
    let postgres = Postgres::new(programs, data.clone(), "secret".to_owned());
    postgres.start().unwrap();

    fs::remove_dir_all(data.parent().unwrap()).unwrap();
    postgres.stop();

    assert_eq!(server.wait().unwrap().signal(), Some(2));
}
