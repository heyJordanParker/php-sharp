//! The pool a `Database` borrows its connection from, on tokio's paused clock.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sharp::IDLE;
use sharp::MOST;
use sharp::Pool;
use sharp::Pooled;
use sharp::WAIT;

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

async fn borrow(pool: &Pool<Fake>, open: &Arc<AtomicUsize>, resets: bool) -> Result<u64, String> {
    pool.open(b"one address", async {
        open.fetch_add(1, Ordering::SeqCst);

        Ok(Fake { open: Arc::clone(open), resets })
    })
    .await
}

fn on_a_paused_clock(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("the runtime builds")
        .block_on(test);
}

#[test]
fn a_scope_past_the_most_connections_waits_and_then_names_the_limit() {
    static POOL: Pool<Fake> = Pool::new();
    on_a_paused_clock(async {
        let open = Arc::new(AtomicUsize::new(0));
        for _ in 0..MOST {
            borrow(&POOL, &open, true).await.expect("a place is free");
        }
        let waiting = tokio::spawn({
            let open = Arc::clone(&open);
            async move { borrow(&POOL, &open, true).await }
        });
        tokio::time::sleep(WAIT - Duration::from_millis(1)).await;
        assert!(!waiting.is_finished());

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
    static POOL: Pool<Fake> = Pool::new();
    on_a_paused_clock(async {
        let open = Arc::new(AtomicUsize::new(0));
        let first = borrow(&POOL, &open, true).await.expect("opened");
        POOL.close(first).await;
        tokio::time::sleep(IDLE - Duration::from_millis(1)).await;
        assert_eq!(open.load(Ordering::SeqCst), 1);

        let again = borrow(&POOL, &open, true).await.expect("borrowed");
        assert_eq!(open.load(Ordering::SeqCst), 1);
        POOL.close(again).await;
        tokio::time::sleep(IDLE + Duration::from_millis(1)).await;

        assert_eq!(open.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn a_connection_that_cannot_be_reset_is_closed() {
    static POOL: Pool<Fake> = Pool::new();
    on_a_paused_clock(async {
        let open = Arc::new(AtomicUsize::new(0));
        let borrowed = borrow(&POOL, &open, false).await.expect("opened");

        POOL.close(borrowed).await;

        assert_eq!(open.load(Ordering::SeqCst), 0);
    });
}
