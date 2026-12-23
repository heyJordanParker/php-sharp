# The suite does each shared step once

The thread is #th_qxth7y5icvig. This is its first part. #th_rri3sryoj3dz is the second, and it takes most of the `.phpt` tests' time away. What is left after both is measured, and designed then.

## Problem

A builder's whole suite must finish in under 30 seconds on the test host, and under 2 minutes in CI. It costs about 1,800 processor seconds, and much of that is one step done again and again. Measured by the speed lane on 0.24.140 and 0.24.148, #th_qxth7y5icvig-4fac and #th_qxth7y5icvig-4q1d:

| Step | Runs now | CPU s | Runs needed |
| --- | --- | --- | --- |
| A test starts `php-http`, which starts one worker for each core | 459 starts | 557 | one for each starting state: 78 of the 148 tests of `http.rs` have 8 |
| The spec run compiles its 101-file harness and reads the spec, once for each slice | 71 | ~142 | 1 |
| One test of the hosts folder makes 800 projects, and each rescans all | 1 test | 70 | 80 folders at most, in place of 800 |
| Rust tests read the same standard library and prelude into a codebase | ~5,000 | ~53 | once for each thread |
| `sharp/bin/build-mago` replaces an unchanged `sharp`, and macOS checks the new file on its first start | every run | 4.7 s of waiting | 0 |

Source: the language owner, 12-23, "TESTS TAKE LESS THAN 2 F*CKING MINUTES. THE FULL F*CKING SUITES."

## sharp

### Capabilities
none. A test that is shared still checks what it checked.

### Precedent
Google's testing practice stays. xUnit's class fixture, which ASP.NET Core's own tests use for `WebApplicationFactory`: tests with one starting state share one server, and a test that changes the state has its own.

### API changes
none.

### Depends on
unchanged.

## Overlaps

#th_rri3sryoj3dz owns the `.phpt` files and their double compile. This design leaves both as they are.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes, xUnit's fixtures, for all five steps.
2. **Does each Precedent still hold?** Yes.
3. **From first principles:** a starting state is made once, and each test adds only what it changes.
4. **Does today's Architecture support that?** Yes. Rust's `LazyLock` holds a value for a whole test binary.
5. **One call per action?** `http.rs` gets one function that gives the shared server of a front and its settings.

### The five changes

1. **Servers.** The 78 tests in #th_qxth7y5icvig-4q26 use the shared server of their group. The 70 in #th_qxth7y5icvig-4q2a keep their own. A shared server lives for the test binary, and ends with it.
2. **Spec.** One process compiles the harness once. Each worker project starts as a copy of that compiled harness, and one pool runs every example. CI's two jobs each do so for their half.
3. **Hosts folder.** The test keeps its 800 projects, as 10 rounds of 8 threads with 10 projects each, and each round starts with an empty folder. Two first builds at once are what it guards, so it can't become one compile. With the old bug put back it failed 20 of 20 runs, and it passes 20 of 20 on today's code, for 6 CPU seconds in place of 41.
4. **Codebases.** Each test binary fills in the standard library and the prelude once, and each case starts from a copy. It stays in the test binary's memory, never on disk.
5. **The `sharp` file.** `build-mago` leaves the file in place when the new one holds the same bytes.

### What must not happen

- No test is dropped, skipped, made weaker or moved to another run.
- Nothing is kept from one run to the next. The only sharing is inside one run.
- `php-http` gets no setting for the number of its workers. That would be a Capability made only for our tests.
- A test that fails alone must also fail in the shared run. A server that died fails every test of its group by name.

## Verification

1. **Servers:** the 148 tests pass 10 times in a row, with the order of the tests changed each time. Break one behavior in `php-http`, and the test that checks it is red.
2. **Spec:** `sharp/bin/spec` lists the same examples with the same results as before. One example with a wrong claim is red.
3. **Codebases:** the analyzer, `sharp-bridge`, `orchestrator` and `converter` binaries pass with 1 thread and with 20.
4. **Counts:** each binary runs as many tests as before.

## Done when

1. The five steps' processor seconds are measured before and after, on the test host. The five together fall from about 820 to at most 350.
2. The whole suite's processor seconds and wall time are posted after it, so the next part is designed on them.

## Revisions

1. First version.
2. The hosts folder test keeps its builds at once, in rounds.
