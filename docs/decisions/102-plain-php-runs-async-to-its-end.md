# 102. Plain PHP runs an `async` call to its end

PHP#'s async model copies Rust's: `async` functions and closures run nothing until something awaits them, and
synchronous code runs one to its end with `block_on`. Plain PHP can't wait, and a project can't edit the plain PHP that
calls it, as a framework's container calls a lambda or a plain PHP interface's method.

## Decision

Plain PHP's call of an `async` function, method or lambda runs the call to its end, with nothing written at the call,
as section 34 already does for an `async` member. It departs from Rust in two parts with that one cause:

- **No `block_on` is written.** Rust makes synchronous code write `block_on` to run an async call to its end. PHP# runs
  it to its end wherever plain PHP calls an `async` function, method or lambda.
- **A running chain gets a nested driver.** Rust's `block_on` inside a running tokio runtime panics. PHP# runs a driver
  of its own for the call instead: the call is blocked, no `Clock.timeout` of the chain cuts it, and every other call of
  the request waits until it ends. A deadline that passes meanwhile stops the chain at its next `await`.

So a method that implements or overrides a plain PHP method may be `async`, and a lambda plain PHP receives may be
`async`. One of PHP's own functions, as `array_map`, runs inside the engine, which sees the PHP# method as its caller and
gives back the `Async` unstarted, so the compiler refuses an `async` lambda passed straight to one.
