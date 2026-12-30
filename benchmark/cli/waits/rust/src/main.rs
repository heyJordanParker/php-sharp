use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

async fn doubled(x: i64) -> i64 {
    x * 2 % 1_000_003
}

async fn stepped(x: i64) -> i64 {
    let once = doubled(x).await;

    once + doubled(once + 1).await
}

async fn run() -> i64 {
    let mut total = 0;
    for i in 0..1_000_000 {
        // The box is what a call through a trait, or one that calls itself, takes.
        let step: std::pin::Pin<Box<dyn Future<Output = i64>>> = Box::pin(stepped(std::hint::black_box(i)));
        total = (total + step.await) % 1_000_003;
    }

    total
}

fn main() {
    let mut run = pin!(run());
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(total) = run.as_mut().poll(&mut context) {
            println!("{total}");
            return;
        }
    }
}
