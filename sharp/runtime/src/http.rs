//! `Http` of a native program: the client of `sharp-http` on one I/O thread of the process, which every thread's calls
//! share, so a connection one thread opened serves another's next call.
//!
//! A step of a call starts with `sharp_http_start`, whose value holds it: a step that is let go of before it is over
//! ends where it stands, as when `Clock.timeout` stops the code that waits for it.

use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;

use bytes::Bytes;
use sharp_http::HttpClient;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::compiled::Words;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::pending;
use crate::resource::Resource;
use crate::value::Slot;
use crate::value::Text;

/// The I/O thread, and the client its first step makes.
struct Client {
    thread: Handle,
    http: OnceLock<Result<Arc<HttpClient>, String>>,
}

impl Client {
    async fn run(&self, request: Bytes) -> Vec<u8> {
        match self.http.get_or_init(|| HttpClient::new().map(Arc::new)) {
            Ok(http) => http.run(request).await,
            Err(error) => failure(error),
        }
    }
}

/// How `sharp-http` says that a step failed.
fn failure(why: &str) -> Vec<u8> {
    [b"-", why.as_bytes()].concat()
}

/// The process's client, or `None` where the system gives it no thread.
fn client() -> Option<&'static Client> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();

    CLIENT
        .get_or_init(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
            let thread = runtime.handle().clone();
            std::thread::Builder::new()
                .name("sharp-io".to_owned())
                .spawn(move || runtime.block_on(std::future::pending::<()>()))
                .ok()?;

            Some(Client { thread, http: OnceLock::new() })
        })
        .as_ref()
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A step that runs, and its answer once it is over.
struct Step {
    answer: Arc<Mutex<Option<Vec<u8>>>>,
    running: Option<AbortHandle>,
}

impl Drop for Step {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.abort();
        }
    }
}

/// A request that runs once nothing holds it.
struct Closing(Bytes);

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(client) = client() {
            client.thread.spawn(client.run(std::mem::take(&mut self.0)));
        }
    }
}

/// Starts the step `request` names, and gives the value that holds it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_start(request: ManuallyDrop<Text>) -> Words {
    let request = Bytes::copy_from_slice(&request);
    let answer = Arc::new(Mutex::new(None));
    let running = client().map(|client| {
        let (answered, arrives) = oneshot::channel();
        let step = client.thread.spawn(async move { answered.send(client.run(request).await) });
        let answer = Arc::clone(&answer);
        pending::start(async move {
            let given = arrives.await.unwrap_or_else(|_| failure("the request was cancelled"));
            *lock(&answer) = Some(given);
        });

        step.abort_handle()
    });
    if running.is_none() {
        *lock(&answer) = Some(failure("the I/O thread cannot start"));
    }

    Words::of(Mixed::Resource(Resource::keeping(Box::new(Step { answer, running }))))
}

/// What `used` makes of the step that `step` holds.
///
/// # Safety
///
/// `step` points at the two words of a value `sharp_http_start` gave.
unsafe fn with_step<R>(step: *const Slot, used: impl FnOnce(&Step) -> R) -> Option<R> {
    // SAFETY: the caller's contract above.
    match &*borrowed(unsafe { &*step }) {
        Mixed::Resource(held) => held.with_kept(used),
        _ => None,
    }
}

/// Whether the step has its answer.
///
/// # Safety
///
/// As [`with_step`] says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_http_over(step: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { with_step(step, |step| lock(&step.answer).is_some()) }.unwrap_or(true)
}

/// Takes the answer of a step that is over.
///
/// # Safety
///
/// As [`with_step`] says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_http_answer(step: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let answer = unsafe { with_step(step, |step| lock(&step.answer).take()) };

    Text::new(answer.flatten().unwrap_or_default())
}

/// A value that runs the step `request` names once nothing holds it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_closing(request: ManuallyDrop<Text>) -> Words {
    let closing = Closing(Bytes::copy_from_slice(&request));

    Words::of(Mixed::Resource(Resource::keeping(Box::new(closing))))
}
