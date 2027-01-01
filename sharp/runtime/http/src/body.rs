//! The body a request sends and the one its answer gives.

use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use bytes::Bytes;
use bytes::BytesMut;
use http_body_util::BodyExt;
use hyper::body::Frame;
use hyper::body::Incoming;
use hyper::body::SizeHint;
use tokio::sync::mpsc;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::race;

/// What one read of a streamed answer gives at most before it stops taking parts that are there already.
const READ: usize = 64 * 1024;

/// The parts of a body that is written while it is sent.
pub(crate) type Parts = mpsc::Receiver<Part>;

pub(crate) enum Part {
    Bytes(Bytes),
    /// The body is whole. Parts that stop without it were cut short.
    End,
}

pub(crate) enum Source {
    Whole(Bytes),
    Parts(Parts),
    Ended,
}

/// A request's body. It lets go of `_sent` with itself, once hyper has the last of it.
pub(crate) struct Body {
    source: Source,
    _sent: oneshot::Sender<Infallible>,
}

impl Body {
    pub(crate) fn new(source: Source, sent: oneshot::Sender<Infallible>) -> Self {
        let source = match source {
            Source::Whole(bytes) if bytes.is_empty() => Source::Ended,
            source => source,
        };

        Self { source, _sent: sent }
    }
}

/// The writer of a streamed body went away before its end, so the request is broken off and no server takes a part of
/// the body for all of it.
#[derive(Debug)]
pub(crate) struct CutShort;

impl fmt::Display for CutShort {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the request's body was cut short")
    }
}

impl std::error::Error for CutShort {}

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = CutShort;

    fn poll_frame(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, CutShort>>> {
        let (next, source) = match &mut self.source {
            Source::Ended => return Poll::Ready(None),
            Source::Whole(bytes) => (Some(Ok(Frame::data(std::mem::take(bytes)))), Source::Ended),
            Source::Parts(parts) => match parts.poll_recv(context) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Part::Bytes(bytes))) => return Poll::Ready(Some(Ok(Frame::data(bytes)))),
                Poll::Ready(Some(Part::End)) => (None, Source::Ended),
                Poll::Ready(None) => (Some(Err(CutShort)), Source::Ended),
            },
        };
        self.source = source;

        Poll::Ready(next)
    }

    fn is_end_stream(&self) -> bool {
        matches!(self.source, Source::Ended)
    }

    fn size_hint(&self) -> SizeHint {
        match &self.source {
            Source::Ended => SizeHint::with_exact(0),
            Source::Whole(bytes) => SizeHint::with_exact(bytes.len() as u64),
            Source::Parts(_) => SizeHint::default(),
        }
    }
}

/// How long a call may take.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// When the whole call ends, and the limit it was given.
    pub(crate) total: Option<(Instant, Duration)>,
    /// How long the server may stay silent.
    pub(crate) read: Option<Duration>,
}

/// Why a call ended whose server stayed silent for `limit`.
pub(crate) fn silent(limit: Duration) -> String {
    format!("the server sent nothing within {} milliseconds", limit.as_millis())
}

impl Limits {
    /// Runs `work` within what is left of the call's time.
    pub(crate) async fn whole<T>(&self, work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
        let Some((end, limit)) = self.total else {
            return work.await;
        };

        race::first(work, tokio::time::sleep_until(end))
            .await
            .unwrap_or_else(|| Err(format!("Operation timed out after {} milliseconds", limit.as_millis())))
    }
}

/// An answer's body.
pub(crate) struct Download {
    body: Incoming,
    limits: Limits,
    /// What ended the body while a read still had bytes to give, which the next read gives.
    failed: Option<String>,
}

impl Download {
    pub(crate) fn new(body: Incoming, limits: Limits) -> Self {
        Self { body, limits, failed: None }
    }

    /// The next bytes the server sent, or `None` at the end.
    async fn part(&mut self) -> Result<Option<Bytes>, String> {
        loop {
            let frame = match self.limits.read {
                Some(limit) => {
                    race::first(self.body.frame(), tokio::time::sleep(limit)).await.ok_or_else(|| silent(limit))?
                }
                None => self.body.frame().await,
            };
            match frame {
                None => return Ok(None),
                Some(Err(error)) => return Err(crate::describe(&error)),
                // A body's trailers hold no bytes of it.
                Some(Ok(frame)) => {
                    if let Ok(bytes) = frame.into_data()
                        && !bytes.is_empty()
                    {
                        return Ok(Some(bytes));
                    }
                }
            }
        }
    }

    /// Waits for the next bytes, and takes those after them that are there already, to about 64 KB. Nothing is the end.
    pub(crate) async fn read(&mut self) -> Result<Bytes, String> {
        if let Some(failed) = self.failed.take() {
            return Err(failed);
        }
        let limits = self.limits;
        let Some(first) = limits.whole(self.part()).await? else {
            return Ok(Bytes::new());
        };
        if first.len() >= READ {
            return Ok(first);
        }
        let mut taken = BytesMut::new();
        let mut single = Some(first);
        while taken.len() < READ {
            match race::now(self.part()).await {
                Some(Ok(Some(bytes))) => {
                    if let Some(first) = single.take() {
                        taken.extend_from_slice(&first);
                    }
                    taken.extend_from_slice(&bytes);
                }
                Some(Err(error)) => {
                    self.failed = Some(error);
                    break;
                }
                // At the end, the next read finds it again.
                Some(Ok(None)) | None => break,
            }
        }

        Ok(single.unwrap_or_else(|| taken.freeze()))
    }

    /// The rest of the body.
    pub(crate) async fn whole(&mut self) -> Result<Bytes, String> {
        let limits = self.limits;

        limits
            .whole(async {
                let Some(first) = self.part().await? else {
                    return Ok(Bytes::new());
                };
                let Some(second) = self.part().await? else {
                    return Ok(first);
                };
                let mut body = BytesMut::from(first.as_ref());
                body.extend_from_slice(&second);
                while let Some(bytes) = self.part().await? {
                    body.extend_from_slice(&bytes);
                }

                Ok(body.freeze())
            })
            .await
    }
}
