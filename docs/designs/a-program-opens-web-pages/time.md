# Whose time and chance a page lives on

**On `SystemClock` a page lives in real time,** and each call ends when Playwright's does: `goto` once the page has loaded, `click` once its element was clicked. A tracker that never answers holds neither. The limits are Playwright's, 30 seconds each, and a wait that reaches one throws a `TimeoutException` that names it.

**On a `FakeClock` the page's time stands, and a call moves it.** The call moves the app's clock with it, and ends at the first of these:

- **The page has nothing left to do.** No request is open, no timer that runs once is due within a second, and no animation is on its way to its end. The time moves to each such timer and no further, and stands while a request is open. So a slow machine changes nothing that the page shows.
- **Nothing on it changed for a second of its time,** with no request open.
- **30 seconds of its time have passed** for `goto`, and 5 for any other call.

A timer that comes back, a drawing loop and a live stream hold no call, as Angular's `flush` leaves periodic timers alone. The app answers each request, so one without an answer after 30 real seconds throws a `TimeoutException` that names it.

**On a `FakeRandom` a page's random numbers and ids come from it,** in workers too. On `SystemRandom` they are the system's.
