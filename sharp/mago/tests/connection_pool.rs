//! The pool a `Database` borrows its connection from, on a clock the test moves.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sharp::Clock;
use sharp::IDLE;
use sharp::MOST;
use sharp::Pool;
use sharp::Pooled;
use sharp::WAIT;
use tokio::sync::watch;

/// A connection that counts how many of it are open.
struct Fake {
    open: Arc<AtomicUsize>,
    resets: bool,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Pooled for Fake {
    async fn reusable(&self) -> bool {
        true
    }

    async fn reset(&self) -> bool {
        self.resets
    }
}

#[derive(Clone)]
struct FakeClock(Arc<watch::Sender<Duration>>);

impl FakeClock {
    fn new() -> Self {
        FakeClock(Arc::new(watch::Sender::new(Duration::ZERO)))
    }

    /// Moves the clock on, and lets each task it wakes run.
    async fn advance(&self, by: Duration) {
        tokio::task::yield_now().await;
        self.0.send_modify(|now| *now += by);
        tokio::task::yield_now().await;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.0.borrow()
    }

    fn reaches(&self, time: Duration) -> impl Future<Output = ()> + Send {
        let mut now = self.0.subscribe();

        async move {
            let _ = now.wait_for(|now| *now >= time).await;
        }
    }
}

type FakePool = Pool<Fake, FakeClock>;

async fn borrow(pool: &FakePool, open: &Arc<AtomicUsize>, resets: bool) -> Result<u64, String> {
    pool.open(b"one address", async {
        open.fetch_add(1, Ordering::SeqCst);

        Ok(Fake { open: Arc::clone(open), resets })
    })
    .await
}

fn run(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread().build().expect("the runtime builds").block_on(test);
}

fn pool() -> (Arc<FakePool>, FakeClock) {
    let clock = FakeClock::new();

    (Arc::new(Pool::timed_by(clock.clone())), clock)
}

#[test]
fn a_scope_past_the_most_connections_waits_and_then_names_the_limit() {
    run(async {
        let (pool, clock) = pool();
        let open = Arc::new(AtomicUsize::new(0));
        for _ in 0..MOST {
            borrow(&pool, &open, true).await.expect("a place is free");
        }
        let waiting = tokio::spawn({
            let (pool, open) = (Arc::clone(&pool), Arc::clone(&open));
            async move { borrow(&pool, &open, true).await }
        });
        clock.advance(WAIT - Duration::from_millis(1)).await;
        assert!(!waiting.is_finished());

        clock.advance(Duration::from_millis(1)).await;
        let refused = waiting.await.expect("the task ran");

        assert_eq!(
            refused,
            Err("all 100 connections a process opens to one database were in use for 15 seconds".to_owned())
        );
        assert_eq!(open.load(Ordering::SeqCst), MOST);
    });
}

#[test]
fn a_connection_given_back_is_borrowed_again_until_nobody_used_it_for_the_idle_time() {
    run(async {
        let (pool, clock) = pool();
        let open = Arc::new(AtomicUsize::new(0));
        let first = borrow(&pool, &open, true).await.expect("opened");
        pool.close(first).await;
        clock.advance(IDLE - Duration::from_millis(1)).await;
        assert_eq!(open.load(Ordering::SeqCst), 1);

        let again = borrow(&pool, &open, true).await.expect("borrowed");
        assert_eq!(open.load(Ordering::SeqCst), 1);
        pool.close(again).await;
        clock.advance(IDLE - Duration::from_millis(1)).await;
        assert_eq!(open.load(Ordering::SeqCst), 1);
        clock.advance(Duration::from_millis(1)).await;

        assert_eq!(open.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn a_connection_that_cannot_be_reset_is_closed() {
    run(async {
        let (pool, _) = pool();
        let open = Arc::new(AtomicUsize::new(0));
        let borrowed = borrow(&pool, &open, false).await.expect("opened");

        pool.close(borrowed).await;

        assert_eq!(open.load(Ordering::SeqCst), 0);
    });
}
