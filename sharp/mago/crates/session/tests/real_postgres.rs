//! A real PostgreSQL from conda-forge, installed and started as a project's session does it. It needs the network, and
//! it is what shows the installer and the server work on each system `sharp` runs on.

use std::process::Command;
use std::time::Duration;
use std::time::Instant;

use mago_database::process;
use mago_database::project::this_platform;
use mago_session::Session;
use mago_session::postgres::Postgres;
use mago_session::postgres::give_logins;

/// Stops the sessions' servers when the test ends, a failed one too, so no server outlives it.
struct Stopping(Session);

impl Drop for Stopping {
    fn drop(&mut self) {
        self.0.stop_idle(Duration::ZERO);
    }
}

#[test]
fn postgresql_from_conda_forge_answers_through_a_session() {
    let folder = tempfile::tempdir().unwrap();
    let cache = folder.path().join("cache");
    let programs = folder.path().join("programs");
    let platform = this_platform();
    let channel = "https://conda.anaconda.org/conda-forge";
    let picked = mago_conda::pick(channel, platform, &["postgresql"], &cache).unwrap();
    mago_conda::install(&picked, platform, &programs, &cache).unwrap();
    let session = Stopping(Session::new(Instant::now));
    let data = folder.path().join(".data/postgresql");
    let port = session.0.listen(Postgres::new(programs.clone(), data, "secret".to_owned())).unwrap();

    let query = |user: &str, sql: &str| {
        let read = process::output(
            Command::new(programs.join("bin/psql"))
                .args(["-h", "127.0.0.1", "-U", user, "-d", "postgres", "-X", "-q", "-tAc", sql, "-p"])
                .arg(port.to_string())
                .env("PGPASSWORD", "secret"),
        )
        .unwrap();

        String::from_utf8_lossy(if read.status.success() { &read.stdout } else { &read.stderr }).into_owned()
    };
    // As a migration does it: a role with no login, and a policy that shows it some of the rows.
    query(
        "sharp",
        "create table orders (shop text); insert into orders values ('a'), ('b'); \
        create role shop_a; grant select on orders to shop_a; alter table orders enable row level security; \
        create policy own on orders to shop_a using (shop = 'a')",
    );

    give_logins(&programs, port, "secret", &["shop_a".to_owned(), "reports".to_owned(), "sharp".to_owned()]).unwrap();
    // Each run gives them again.
    give_logins(&programs, port, "secret", &[]).unwrap();
    // The app's own login creates its tables, and a policy its own table forces holds it too.
    query(
        "sharp_app",
        "create table notes (shop text); insert into notes values ('a'), ('b'); \
        alter table notes enable row level security; alter table notes force row level security; \
        create policy own on notes using (shop = 'a')",
    );
    assert_eq!(query("sharp_app", "select string_agg(shop, ' ') from notes"), "a\n");

    assert_eq!(query("shop_a", "select string_agg(shop, ' ') from orders"), "a\n");
    // A user no migration made reads the tables made after it too, and row security applies to it.
    assert_eq!(query("reports", "select count(*) from orders"), "0\n");
    query("sharp", "create table later (x int); insert into later values (1)");
    assert_eq!(query("reports", "select x from later"), "1\n");
    assert_eq!(
        query("sharp", "select rolsuper from pg_roles where rolname in ('shop_a', 'reports', 'sharp_app')"),
        "f\nf\nf\n"
    );
}
