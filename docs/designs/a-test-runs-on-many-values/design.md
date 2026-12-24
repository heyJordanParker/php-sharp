# A test with a parameter runs on many values

## Request

The language owner, 12-24, on a law that also runs as a test:

> This leaks test logic into production & makes the two systems harder t omix up becaues they share a language pattern

- The test stands in `tests/`, and never on a law.

> okay, so tests basically start supporting our conditions?

> yeah, that's fine

- A test method takes a parameter with `when`, as any method does. `sharp test` picks the values.

> just make sure it's fast, of course

- 100 values take 24 microseconds for a plain method and 16 ms for a SQLite database, and one value ends after 200 ms, Hypothesis's `deadline`. `## Done when` holds the limits.

> A value that takes too long fails the test
> precedent?
>
> I need a system precedent for everything.

- Hypothesis is copied whole, its `deadline` of 200 ms included. `### Precedent` names each part.

## Related requests

- **12-24:** "take the safety & correctness ideas from here & apply it inside php# natively". This is tear's test over values.
- **12-24:** "there's ONE correct way to do shit & agents don't have to use nuance to pick." `## Overlaps` says which is a law.
- **12-23:** "Tests your change can not reach are skipped." These too.

## Problem

A developer wants a rule to hold for every price, and the rule is about a `float`, a text or a database. The build can't prove it, so it can't be a law. They write a test with the two or three prices they think of, and the price that breaks the rule is another one.

One case: half of a price is less than the price. It holds for each price a person writes down. For a price so large that it became infinite, half of it is just as large. I ran that on 0.24.170, and the check fails.

Today a test with a parameter builds and then fails when it runs, because nothing passes it a value.

## Why

An agent states the rule once, and the values it didn't think of are tried for it.

## Goal

"Take the best from tear".

## Current state

`[Test(arguments: [1.0, 2.5])]` runs a test once for each value the developer lists. With no list, a test with a parameter fails when it runs.

## Solution

A test with a parameter and no list runs on 100 values that meet its `when`. The first value that fails is made smaller for as long as it still fails, and `sharp test` prints the smallest one.

## User's perspective

- **They can** test a rule on values they didn't think of.
- **Stays:** a test without a parameter, and one with `arguments`.
- **They give up** a parameter with no range on a method that loops as often as its number says.

## UX

The case from the Problem:

```csharp title="tests/Fees/FeesTests.sharp"
[Test]
public void halfIsLess(float price) when price > 0.0
{
    Expect.that(Fees.half(price) < price);
}
```

1. They run `sharp test`. It fails, and it names the value:

```text title="sharp test"
✘ Test halfIsLess() recorded an issue at tests/Fees/FeesTests.sharp:13: Expectation failed
  fails for: price = Infinity
```

2. They decide that a price is never infinite, and write `when price > 0.0 && price.isFinite()`.
3. The test passes. The next `sharp test` skips it, until an edit reaches it.

`anyCount(int count)` calls a method that loops `count` times, so its largest number runs for years:

```text title="sharp test"
✘ Test anyCount() recorded an issue at tests/Fees/CountTests.sharp:9: Deadline of 200 ms exceeded
  fails for: count = 9223372036854775807
  help: state the range it takes, as in `when count <= 1000`
```

He approved the test, its `when` and the line `fails for:` on 12-24. The second message is new, and copies Hypothesis's `DeadlineExceeded`.

```diff title="sharp/mago/UX.md, a new section under Run the tests"
+## Run a test on many values
+Sees: a test with a parameter and no `arguments` runs on 100 values that meet its `when`, and counts as one test. When it fails, `sharp test` prints the failure and "fails for: price = Infinity", the smallest value it found, with each parameter by name. It exits 1, and the same value fails again on the next run. A value that runs for more than 200 ms fails the test as "Deadline of 200 ms exceeded", with the value and the help to state a range.
+Goes to: the line of the test.
```

## Architecture

```text
sharp test
  the compiler
    finds each [Test]
    a parameter, and no arguments      <- new
      a maker for each parameter's type
      the bounds its `when` states     <- price > 0.0, count <= 10
      the numbers and texts in the code the test reaches
  the test runner
    a new test object and new services for each value, as for each of `arguments`
    100 values, the plainest first     <- new, sharp/runtime `values`
    a failure: the same value made smaller, at most 500 tries
    prints the smallest one
```

- **The values, in this order.** First the plain ones: 0, 1, -1, the empty text, the empty list. Then the ends of each range `when` states, and the numbers and texts in the code the test reaches, each with its two neighbors. Then letters of other languages, the largest numbers, infinity and not-a-number. Then random ones.
- **The same code gives the same values.** The random ones start from a hash of the test, so a failure comes back on the next run and on every machine. A skipped test stays correct for the same reason.
- **A value is made to meet `when`,** where `when` compares a parameter with a constant. Any other condition is tried on each value, and a value that fails it is dropped.
- **One value gets 200 ms of processor time.** The check that ends a request at its time limit ends it. It isn't shrunk, since each try could take 200 ms.
- **Speed of a plain method.** 1,000,000 prices in one test took 0.22 s more than one price, on 0.24.170. So 100 values take 24 microseconds, beside the 50 a plain test takes.
- **Speed of a database.** A test that writes and reads a row, with new services and a SQLite database for each value, took 0.15 s more on 1,000 values than on 100. So 100 values take 16 ms, and 500 tries to shrink a failure take 80 ms.

The five questions:

1. One Precedent, Hypothesis, copied whole. `### Precedent` holds its parts and the deviations.
2. The Module's Precedent holds.
3. The facts are the parameter's type and its `when`. Both stand in the signature, and the values are worked out from them.
4. Today's Architecture supports it: `[Test]` already runs once for each argument, and the compiler already knows what a test reaches.
5. Yes: `sharp test`.

```diff title="docs/decisions/108-a-tried-rule-is-a-test.md"
+A rule the build proves is a law, in the app's code. A rule that is tried on values is a test with a parameter, in `tests/`.
+Rejected: `[Test]` on a law, because test code would stand in production, and a tried rule would read like a proven one.
```

## sharp, `sharp/mago`

### Capabilities

```diff
 # Capabilities
 
 ## Projects and packages
 - A developer can install PHP# with one command.
 - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
 - A PHP# developer can set the web server in sharp.toml.
 - A PHP# developer can set the extension hosts in sharp.toml.
 - A PHP# developer can move a composer.json project to a sharp.toml, once.
 - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
 - A PHP# developer can pin each package's version in composer.lock.
 - A PHP# developer can install a project's packages.
 - A PHP# developer can require a package and install it.
 - A PHP# developer can use any Composer repository.
 - A PHP# developer can run Composer plugins and scripts.
 - A PHP# developer can set which package versions are stable enough.
 - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
 - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
 - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
 - A PHP# developer can remove and update a package.
 - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
 - A PHP# developer can see why a package is installed.
 - A PHP# developer can keep a registry's login outside the project.
 - A PHP# developer can keep several projects in one repository under one sharp.lock.
 - A PHP# developer can build, test, format and restore all of them at once.
 - A PHP# developer can use one project of a workspace from another.
 - A PHP# developer can write a library, whose public classes need no user in its own project.
 - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
 - A PHP# developer can run every command from any folder inside a project.
 - A PHP# developer can split sharp.toml across several files.
 
 ## Build
 - A PHP# developer can check a project.
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
 - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
 - A PHP# developer can compile a project.
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
 - A PHP# developer can have a project checked and compiled again after each save.
 - A PHP# developer can format a project.
 - A PHP# developer can apply a project's fixes.
 - A PHP# developer can publish a project with only what the runtime reads.
 - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
 - A PHP# developer can push that image to a registry with the login Docker already keeps.
 - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
 - A PHP# developer can publish one image for several processor types.
 - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
 - A PHP# developer can convert PHP files into PHP# files.
 - A PHP# developer can move a class into another namespace.
 - A PHP# developer can move every class of a namespace into another namespace.
 
 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can test an app against a real database or server.
 - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
 - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
 - A PHP# developer can make an outside service fail in a test. (not built)
-- A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
+- A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails.
 - A PHP# developer can run a list's map or filter on every core.
 - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
 - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
 - A PHP# developer can set a task's folder and its environment variables.
 - A PHP# developer can run any installed package's program in a task, test-only packages included.
 - A PHP# developer can skip a task when nothing it reads or writes changed.
 - A PHP# developer can list the project's tasks with their descriptions.
 
 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.
 
 ## Inspect
 - A PHP# developer can see a file's syntax tree.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

```diff
+- A test on many values: Hypothesis.
```

```text
Hypothesis                          sharp test
@given(st.floats())                 the parameter's type
assume, filter                      `when`
max_examples = 100                  100 values
constants of the project's code     the same
shrinking                           the same, at most 500 tries
deadline = 200 ms                   the same
HealthCheck.filter_too_much         fewer than 100 of 1,000 values meet `when`
derandomize, on in CI               always on
```

Deviations. The seed is fixed on every machine, because `sharp test` skips a test that passed. The deadline counts processor time, so a busy machine fails no value and it holds in CI, where Hypothesis turns it off. It stops a value while it runs, where Hypothesis measures it afterwards.

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

```diff title="docs/spec.md, tests"
+- **A test with parameters and no `arguments`** runs on 100 values of them that meet its `when`.
+- **A parameter may be** an `int`, a `float`, a `bool`, a `string`, an enum, a `List`, a `Map`, a `Set`, a tuple, any of these that may be `null`, and a struct or a class whose public constructor takes only these. That constructor's own `when` is met. Any other type is a compile error at the parameter, which says to create the value inside the test.
+- **A value that runs for more than 200 ms** fails the test, and the message says to state the range.
+- **A condition that almost no value meets** fails the test: 1,000 values were tried and fewer than 100 met it. The message gives the count, and says to state a range, or to build the value in the test.
+- **`when` on a test that takes no parameter** is a compile error.
+- **A test whose every check the build can prove** is a compile error that writes the law, as today.
```

### Depends on

- What it uses today.

## sharp-runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

### Precedent

Unchanged.

### API

```diff
 - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `hash`, `url`, `clock`, `file`, `network`, `random`, `version` and `array`.
 - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
 - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
 - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other.
 - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
 - A native web program links `web`, which holds the library and the server, and calls `sharp_serve` with the function that answers a request. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`.
+- The values a test or a law is tried on: `values` makes a value of a type, the plainest first, and makes a value smaller.
```

### Depends on

- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- tokio, h2 and rustls, which the server runs on.

## Related work

Decisions:

- `057-laws-and-lean-files.md`: a law covers every value, and a list of checks doesn't. A test on many values proves nothing, and says so by standing in `tests/`.

Designs:

- `php-leaves-the-compiler/design.md`: tests run in the native build. This is built on it.
- `tests-an-edit-reaches/design.md`: what a test reaches, which the constants come from.
- `a-rule-holds-after-every-short-run/design.md`: a test over runs of calls. Its calls take their arguments from `values`.

## Overlaps

- **A law and a test.** When the build can prove the rule, it is a law, and a test of it is a compile error today. Everything else is a test.
- **`arguments`** stays for values that have a name in the business, such as three customers' real addresses.

## Plan

1. `values` in `sharp/runtime`, for each type of the list.
2. The bounds from `when`, and the constants of the code a test reaches.
3. `sharp test` runs the values, makes a failure smaller and prints it.

It starts when `sharp test` runs in the native build, so nothing is written twice.

## Verification

- **Values:** for each type, 10,000 values meet a condition with a range, and two runs give the same ones.
- **A failure made smaller:** `cents <= 700` fails for 701, and `name.length() < 3` fails for "aaa".
- **`sharp test`:** the case above prints `price = Infinity`, and passes with the second condition.
- **A long value:** `anyCount(int count)` on a method that loops `count` times fails with the message above, and passes with `when count <= 1000`.

## Done when

- The two versions of the test under `## UX` print what stands there.
- `benchmark/speed.php` holds three limits: 1,000 such tests of a plain method take at most 0.1 s more than 1,000 plain tests, one of a SQLite database takes at most 20 ms, and `anyCount` without a range fails within 0.3 s.
- A project without such a test runs its tests in the same time as before.

## Revisions

- 4: Hypothesis's deadline in place of a count of steps.
- 1 to 3: the first, and a limit for one value.
