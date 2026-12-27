//! `Postgres` against stand-ins for `initdb` and `pg_ctl` that record each call and keep the record PostgreSQL keeps.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use mago_session::Server;
use mago_session::postgres::Postgres;

const INITDB: &str =
    "#!/bin/sh\necho initdb >> \"$(dirname \"$0\")/../calls\"\nmkdir -p \"$2\"\necho 19 > \"$2/PG_VERSION\"\n";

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

fn project() -> (tempfile::TempDir, Postgres) {
    let folder = tempfile::tempdir().unwrap();
    let programs = folder.path().join("programs");
    fs::create_dir_all(programs.join("bin")).unwrap();
    for (name, script) in [("initdb", INITDB), ("pg_ctl", PG_CTL)] {
        let path = programs.join("bin").join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let data = folder.path().join(".data/postgresql");

    (folder, Postgres { programs, data, password: "secret".to_owned() })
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
    assert!(!folder.path().join(".data/postgresql.password").exists(), "the password file is gone");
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
