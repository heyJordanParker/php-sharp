//! The requests `Sharp.Net`'s `Http` sends, each a call on the thread's event loop, as the database's are.
//!
//! Each thread keeps its own client, whose connections live on that thread's loop.

use std::cell::OnceCell;
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::sync::Arc;

use foldhash::HashMap;
use sharp_http::HttpClient;
use tokio::task::AbortHandle;

use crate::database::Answer;
use crate::database::Failure;
use crate::database::calls;
use crate::value::Text;

thread_local! {
    static CLIENT: OnceCell<Result<Arc<HttpClient>, String>> = const { OnceCell::new() };
    /// What ends each request of the thread nobody took the answer of yet, by its call.
    static SENT: RefCell<HashMap<i64, AbortHandle>> = RefCell::default();
}

/// Sends the request, which `sharp_http` says the form of, and gives its call.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_start(request: ManuallyDrop<Text>) -> i64 {
    let call = calls::start();
    let request = request.to_vec();
    let client = CLIENT.with(|client| client.get_or_init(|| sharp_http::client().map(Arc::new)).clone());
    let sent = calls::event_loop().spawn(async move {
        let answer = match client {
            Ok(client) => sharp_http::run(&client, &request).await,
            Err(why) => Err(why),
        };
        calls::end(call, answer.map(Answer::Bytes).map_err(|why| Failure::refused(&why)));
    });
    SENT.with_borrow_mut(|held| held.insert(call, sent.abort_handle()));

    call
}

/// Whether the request has its answer, or failed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_over(call: i64) -> bool {
    calls::is_over(call)
}

/// Whether the request that is over failed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_failed(call: i64) -> bool {
    calls::has_failed(call)
}

/// The answer of a request that is over, or why it failed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_answer(call: i64) -> Text {
    Text::new(match calls::take(call) {
        Some(Ok(Answer::Bytes(answer))) => answer,
        Some(Err(failure)) => failure.message.into_bytes(),
        _ => Vec::new(),
    })
}

/// Ends the request, which a caller past its time limit no longer waits for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_http_end(call: i64) -> bool {
    if let Some(sent) = SENT.with_borrow_mut(|held| held.remove(&call)) {
        sent.abort();
        calls::forget(call);
    }

    true
}
