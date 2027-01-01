//! The calls that PHP# code takes part in while they run: it writes the body, reads the answer, or cancels.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use tokio::sync::mpsc;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::Call;
use crate::HttpClient;
use crate::Started;
use crate::body::Download;
use crate::body::Part;
use crate::failure_of;
use crate::lock;
use crate::race;
use crate::wire;

/// The parts of a body that wait to be sent before its writer waits.
const WAITING_PARTS: usize = 4;

/// Each exchange under its number, until it is closed.
#[derive(Default)]
pub(crate) struct Exchanges {
    last: AtomicU64,
    open: Mutex<HashMap<u64, Exchange>>,
}

struct Exchange {
    failure: String,
    /// Takes the parts of a streamed body, until the answer is asked for.
    upload: Option<mpsc::Sender<Part>>,
    /// The call, until its answer is asked for.
    call: Option<JoinHandle<Result<Started, String>>>,
    abort: tokio::task::AbortHandle,
    /// Whether the answer's body is read a part at a time.
    streams: bool,
    download: Arc<tokio::sync::Mutex<Option<Download>>>,
    /// Goes with the exchange, which ends whatever still waits for it.
    closed: watch::Sender<()>,
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

/// What a step of a closed exchange gives.
fn cancelled() -> String {
    "the request was cancelled".to_owned()
}

/// What `step` gives, unless the exchange closes first.
async fn until_closed<T>(
    mut closed: watch::Receiver<()>,
    step: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    race::first(step, async { while closed.changed().await.is_ok() {} }).await.unwrap_or_else(|| Err(cancelled()))
}

impl HttpClient {
    /// Starts the call, its body from what `write` is given when `uploads`, and gives the exchange's number.
    pub(crate) fn begin(self: &Arc<Self>, call: Call, uploads: bool, streams: bool) -> u64 {
        let failure = failure_of(&call.url);
        let (upload, parts) = mpsc::channel(WAITING_PARTS);
        let (upload, parts) = if uploads { (Some(upload), Some(parts)) } else { (None, None) };
        let client = Arc::clone(self);
        let call = tokio::spawn(async move { client.start(call, parts).await });
        let number = self.exchanges.last.fetch_add(1, Ordering::Relaxed) + 1;
        let exchange = Exchange {
            failure,
            upload,
            abort: call.abort_handle(),
            call: Some(call),
            streams,
            download: Arc::default(),
            closed: watch::channel(()).0,
        };
        lock(&self.exchanges.open).insert(number, exchange);

        number
    }

    /// Hands `bytes` to the request's body once there is room for them. False once the request takes no more, whose
    /// answer says why.
    pub(crate) async fn write(&self, number: u64, bytes: Bytes) -> bool {
        let found = lock(&self.exchanges.open)
            .get(&number)
            .and_then(|exchange| Some((exchange.upload.clone()?, exchange.closed.subscribe())));
        let Some((upload, closed)) = found else {
            return false;
        };
        let written = async { upload.send(Part::Bytes(bytes)).await.map_err(|_| String::new()) };

        until_closed(closed, written).await.is_ok()
    }

    /// Ends the request's body and gives its answer: whole, or its head alone when its body is read with `read`.
    pub(crate) async fn answer(&self, number: u64) -> Result<Vec<u8>, String> {
        let found = lock(&self.exchanges.open).get_mut(&number).and_then(|exchange| {
            Some((
                exchange.upload.take(),
                exchange.call.take()?,
                exchange.streams,
                Arc::clone(&exchange.download),
                exchange.closed.subscribe(),
                exchange.failure.clone(),
            ))
        });
        let Some((upload, call, streams, download, closed, failure)) = found else {
            return Err(cancelled());
        };
        let answered = async {
            if let Some(upload) = upload {
                // A request that takes no more of its body has its answer, or its failure, already.
                let _ = upload.send(Part::End).await;
            }
            let started = call.await.map_err(|_| cancelled())??;
            if streams {
                let head = wire::answer(started.status, &started.headers, &[]);
                *download.lock().await = Some(started.download);

                return Ok(head);
            }
            let answer = started.whole().await.map_err(|error| format!("{failure}{error}"))?;

            Ok(wire::answer(answer.status, &answer.headers, &answer.body))
        };
        let answered = until_closed(closed, answered).await;
        if !streams || answered.is_err() {
            self.close(number);
        }

        answered
    }

    /// The next bytes of the answer's body, or nothing at its end.
    pub(crate) async fn read(&self, number: u64) -> Result<Bytes, String> {
        let found = lock(&self.exchanges.open)
            .get(&number)
            .map(|exchange| (Arc::clone(&exchange.download), exchange.closed.subscribe(), exchange.failure.clone()));
        let Some((download, closed, failure)) = found else {
            return Err(cancelled());
        };
        let read = until_closed(closed, async {
            match download.lock().await.as_mut() {
                Some(download) => download.read().await.map_err(|error| format!("{failure}{error}")),
                None => Err(format!("{failure}the answer isn't there yet")),
            }
        })
        .await;
        // The end and a failure are the last there is to read, and its connection serves the next call.
        if read.as_ref().map_or(true, |bytes| bytes.is_empty()) {
            self.close(number);
        }

        read
    }

    /// Ends the exchange, and with it its connection when its answer isn't read to the end.
    pub(crate) fn close(&self, number: u64) {
        let closed = lock(&self.exchanges.open).remove(&number);
        drop(closed);
    }
}
