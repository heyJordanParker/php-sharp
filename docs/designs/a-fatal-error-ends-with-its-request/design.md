# A request that is cut short ends alone, and every later request is answered

## Request

None of the language owner's for this fault. A web app of ours reported on 12-27 that one page never answered in production, while its thread held a core at 100%.

## Related requests

None found.

## Problem

A visitor leaves a page while it loads. Another visitor then opens a page, and it never comes. The worker that serves it stays busy until the server restarts, so the server has one worker less. The web app took its release back for it.

## Why

A web app stays up after one of its requests fails.

## Goal

None.

## Current state

A request ends early when its client is gone and it writes, and when a fatal error ends it. A later one on the same thread never answers.

## Root cause

1. Plain PHP called an `async` member while the request was already running one. Inside that call the request wrote its response, and its client was gone, so PHP ended the request. A fatal error does the same.
2. While such a call runs, the driver keeps a list of the calls it blocks, and the list points into the stack. `sharp_async_plain_call` takes its entry off only when the call returns. That end is a `longjmp` past that line, and nothing clears the list when the request ends.
3. The next such call on that thread puts its entry at the same place in the stack. Its `outer` is then itself, and `sharp_scope_value` follows it forever.

**Root cause:** the driver keeps what a running call needs in four variables of the thread, and puts them back only when a call returns. That a client who leaves, or a fatal error, also ends a call was never decided.
**Also causes:** nothing else found. The other three variables stay wrong too: how many drivers run, the deadlines, and the blocked deadline.
**Proof:** on 0.24.223, one request with a fatal error inside the call, then four ordinary ones: the first answers, and three never do. With the same error just before the call, all answer 200. After a client that left, none of four answers, in both of two runs. When that request ignores that its client left, all four answer.
**Decided by:** the PHP# orchestrator.

## Solution

The driver puts back everything it changed when a request is cut short, as it does when a call returns.

## Ways

| What has to be true | A: the driver restores on both ways out | B: clear the variables when a request starts | C: a limit on the two loops |
| --- | --- | --- | --- |
| Every later request is answered | yes | yes | yes |
| A shutdown function after the fatal error reads no dead stack | yes | no, it runs before the next request starts | no |
| Later requests count no driver that ended | yes | yes | no |

## User's perspective

- **They can** rely on every request being answered after one failed.
- **Stays:** the 500 of the failed request, its log line, and every rule of `async`.
- **They give up** nothing.

## UX

None.

## Architecture

```diff
  sharp_async_drive
+   keeps the driver's state as it stands on entry
    runs the call to its end
-   lowers the count of running drivers, on return only
+   puts the kept state back, on return and on a fatal error, which then goes on
```

- **The fault:** four variables of the thread describe one thing, the calls that run now, and each has its own line that puts it back.
- **The state:** the count of drivers, the deadlines, the blocked deadline and the blocked calls become one struct, so a variable added later is put back with them.
- **The running task and scope**, which a step sets for its fiber, are put back at the same place.
- **The boundary:** `sharp_async_drive` is the one way into a chain. A call that blocks a chain always runs inside an outer drive, so restoring there covers each of them.

The five questions:

1. Yes, PHP's engine: a `zend_catch` puts back what its function changed and calls `zend_bailout` again, as `sharp_run_program` does already.
2. Yes.
3. One fact, which calls run now on this thread. It ends when they end, however they end.
4. Yes. `zend_try` is there for this.
5. Yes. No call is added.

No decision is added.

## The driver, `ext/sharp`

### Capabilities

None changed.

### Precedent

Unchanged: PHP's engine.

### API

None changed.

### Depends on

Unchanged.

## Related work

Decisions: none.
Designs: none.
Other projects: the web app that reported it runs its page on the released build.

## Overlaps

None.

## Verification

1. In `sapi/http/tests/http.rs`: a client leaves while its request writes inside a plain PHP call of an `async` member, then come eight ordinary requests. All eight answer 200, and no thread stays busy.
2. The same after a request with a fatal error inside the call, one that passes its time limit inside the call, and one that runs out of memory there.
3. A shutdown function that calls an `async` member after the fatal error runs to its end.
4. The scenarios of `benchmark/speed.php` that run `async` calls take no more instructions than before, within the noise of the run.

## Done when

1. Check 1 passes on the build of the land run. It fails on 0.24.223.
2. Checks 2 and 3 pass on the same build.

## Revisions

2. Adds the client that leaves, which is what happened in production.
1. First version.
