//! The part of a project's session that stands between an app and its servers. It listens at a port for each server,
//! starts the server when something first connects, passes the bytes on, and stops it once it has been unused.

mod empty;
pub mod folder;
pub mod mysql;
pub mod postgres;
pub mod redis;
pub mod service;
pub mod unprivileged;

use std::io;
use std::net::Ipv4Addr;
use std::net::Shutdown;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;
use std::time::Instant;

/// One server a session runs for its project.
pub trait Server: Send + Sync + 'static {
    /// Starts the server, and returns where it listens once it answers.
    ///
    /// # Errors
    ///
    /// When the server can't be started, or ends before it answers.
    fn start(&self) -> io::Result<SocketAddr>;

    /// Ends the server, keeping what it holds.
    fn stop(&self);

    /// Finds the server a session that is gone left running, so that [`Server::stop`] ends it.
    fn take_over(&self) {}
}

impl Server for Box<dyn Server> {
    fn take_over(&self) {
        (**self).take_over();
    }

    fn start(&self) -> io::Result<SocketAddr> {
        (**self).start()
    }

    fn stop(&self) {
        (**self).stop();
    }
}

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// The servers of one project, each behind a port of its own.
pub struct Session {
    clock: Clock,
    started: Instant,
    servers: Mutex<Vec<Arc<Served>>>,
}

impl Session {
    /// A session that reads the time from `clock`.
    #[must_use]
    pub fn new(clock: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        let started = clock();

        Self { clock: Arc::new(clock), started, servers: Mutex::new(Vec::new()) }
    }

    /// Listens on this computer for `backend`, which the first connection starts, and returns the port.
    ///
    /// # Errors
    ///
    /// When no port can be listened on.
    pub fn listen(&self, backend: impl Server) -> io::Result<u16> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let served = Arc::new(Served {
            port,
            clock: Arc::clone(&self.clock),
            state: Mutex::new(State {
                server: Box::new(backend),
                address: None,
                open: 0,
                used: self.started,
                holders: Vec::new(),
            }),
        });
        locked(&self.servers).push(Arc::clone(&served));
        thread::Builder::new().name(format!("sharp-session-{port}")).spawn(move || {
            for connection in listener.incoming().flatten() {
                let served = Arc::clone(&served);
                thread::spawn(move || served.pass(connection));
            }
        })?;

        Ok(port)
    }

    /// Stops each server that no connection has used for `idle`. True when it stopped one.
    /// Starts the server listened for at `port`, and returns the port it listens at itself, which `user` connects to.
    /// No connection to it is seen, so it counts as in use until [`Session::release`] finds the user gone.
    ///
    /// # Errors
    ///
    /// Returns the error of starting the server, or that none is listened for at `port`.
    pub fn hold(&self, port: u16, user: u32) -> io::Result<u16> {
        let servers = locked(&self.servers);
        let served = servers
            .iter()
            .find(|served| served.port == port)
            .ok_or_else(|| io::Error::other(format!("No server is listened for at {port}.")))?;
        let mut state = locked(&served.state);
        let address = match state.address {
            Some(address) => address,
            None => state.server.start()?,
        };
        state.address = Some(address);
        if !state.holders.contains(&user) {
            state.holders.push(user);
        }

        Ok(address.port())
    }

    /// Ends the hold of each user that `lives` no longer answers for.
    pub fn release(&self, lives: impl Fn(u32) -> bool) {
        let now = (self.clock)();
        for served in locked(&self.servers).iter() {
            let mut state = locked(&served.state);
            if !state.holders.is_empty() {
                state.used = now;
                state.holders.retain(|user| lives(*user));
            }
        }
    }

    pub fn stop_idle(&self, idle: Duration) -> bool {
        let now = (self.clock)();
        let mut stopped = false;
        for served in locked(&self.servers).iter() {
            // Held while it stops, so a connection that arrives meanwhile starts it again afterwards.
            let mut state = locked(&served.state);
            if state.address.is_some()
                && state.open == 0
                && state.holders.is_empty()
                && now.duration_since(state.used) >= idle
            {
                state.server.stop();
                state.address = None;
                stopped = true;
            }
        }

        stopped
    }

    /// Puts `backend` behind `port`, which [`Session::listen`] returned, in place of the server there. That one is
    /// stopped, and the next connection starts the new one.
    pub fn replace(&self, port: u16, backend: impl Server) {
        if let Some(served) = locked(&self.servers).iter().find(|served| served.port == port) {
            let mut state = locked(&served.state);
            state.server.stop();
            state.address = None;
            state.server = Box::new(backend);
        }
    }

    /// Stops every server, the used ones too, and those an earlier session left running.
    pub fn stop_all(&self) {
        for served in locked(&self.servers).iter() {
            let mut state = locked(&served.state);
            state.server.stop();
            state.address = None;
        }
    }

    /// How many connections are open to all the servers together.
    #[must_use]
    pub fn open_connections(&self) -> usize {
        locked(&self.servers).iter().map(|served| locked(&served.state).open).sum()
    }

    /// How long no connection has been open to any server.
    #[must_use]
    pub fn unused_for(&self) -> Duration {
        let now = (self.clock)();
        let servers = locked(&self.servers);
        let since = |served: &Arc<Served>| {
            let state = locked(&served.state);

            if state.open > 0 || !state.holders.is_empty() { Duration::ZERO } else { now.duration_since(state.used) }
        };

        servers.iter().map(since).min().unwrap_or_else(|| now.duration_since(self.started))
    }
}

struct Served {
    port: u16,
    clock: Clock,
    state: Mutex<State>,
}

struct State {
    server: Box<dyn Server>,
    /// Where the server listens, while it runs.
    address: Option<SocketAddr>,
    /// How many connections are open.
    open: usize,
    /// When a connection last ended.
    used: Instant,
    /// The users that connect to it itself.
    holders: Vec<u32>,
}

impl Served {
    /// Passes `client`'s bytes to the server and back until both sides end, starting the server first when it isn't
    /// running. A server that can't start closes the connection, which the app reports as its driver does.
    fn pass(&self, client: TcpStream) {
        let address = {
            let mut state = locked(&self.state);
            if state.address.is_none() {
                state.address = state.server.start().inspect_err(report).ok();
            }
            let Some(address) = state.address else {
                return;
            };
            state.open += 1;

            address
        };
        // An error ends this connection alone, and both ends see it closed.
        let _ = relay(&client, address);
        let mut state = locked(&self.state);
        state.open -= 1;
        state.used = (self.clock)();
    }
}

/// Says why a server didn't start, on the standard error stream, which a session's process keeps in its log.
#[expect(clippy::print_stderr, reason = "the session's standard error is its log")]
fn report(error: &io::Error) {
    eprintln!("error: {error}");
}

fn relay(client: &TcpStream, address: SocketAddr) -> io::Result<()> {
    let server = TcpStream::connect(address)?;
    client.set_nodelay(true)?;
    server.set_nodelay(true)?;
    thread::scope(|scope| {
        scope.spawn(|| one_way(client, &server));
        one_way(&server, client);
    });

    Ok(())
}

/// Copies what `from` sends to `to` until it ends, then ends that direction of `to`.
fn one_way(mut from: &TcpStream, mut to: &TcpStream) {
    let _ = io::copy(&mut from, &mut to);
    let _ = to.shutdown(Shutdown::Write);
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
