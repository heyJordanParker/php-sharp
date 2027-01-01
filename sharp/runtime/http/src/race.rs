//! Two futures, of which the first to end decides.

use std::future::Future;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;

/// What `work` gives, or `None` when `end` comes first. `work` that is done as `end` comes still counts.
pub(crate) async fn first<T>(work: impl Future<Output = T>, end: impl Future) -> Option<T> {
    let mut work = pin!(work);
    let mut end = pin!(end);

    poll_fn(|context| match work.as_mut().poll(context) {
        Poll::Ready(given) => Poll::Ready(Some(given)),
        Poll::Pending => end.as_mut().poll(context).map(|_| None),
    })
    .await
}

/// What `work` gives when it is ready at once, or `None`. A `work` that waits is let go where it stands.
pub(crate) async fn now<T>(work: impl Future<Output = T>) -> Option<T> {
    first(work, std::future::ready(())).await
}
