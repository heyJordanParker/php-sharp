# How the work after the response is proved

- **The library:** a language test with `TestServer` registers two callbacks in a filter. It expects the newest first, a `scoped` service that is the same object as in the handler and not yet disposed, and the second callback after the first one threw.
- **The host:** a test in `sapi/http/tests` serves an app whose callback waits on a second request. The client has the whole response before the callback goes on. The same holds for a handler that throws, which answers 500.
- **A gone client:** the same test closes its connection during a flushed response, once with a callback and once without. Both handlers stop at their next flush, and their `finally` blocks and `using` values end. The callback runs. It repeats this with the write inside a `timeout`, inside `Async.parallel`, and inside plain PHP that an `async` member called. After each, eight ordinary requests answer 200.
- **Cost:** the processor time of a request with no callback, before and after, in the host's load test. It stays the same.
