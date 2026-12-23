# A test runs on a real database or server when its test module binds one

The thread is #th_ztsvou7rhswz.

## Problem

A PHP# developer can't check that an app works with the real database or server it will run on. A test module that binds `SystemHttp` stops the build with `real-effect-in-test`, so such a check is a console program with no test report.

**Who has it today.** constructor. Its library runs on a real SQLite database and real files. Its builder tried a `[Test]` on `SystemSqliteDatabase` first and got this refusal, so nine TypeScript files start its program and read the database afterwards. They take about 30% of its test time, and its suite is over its 90 s limit. Rule 1 below is built first, alone, in #th_bx2vxchdehki.

**The same rule lets a test run on the real thing with nobody asking for it.** It looks only at what the test class itself takes. Three ways around it were run, and each test built, passed and touched the real thing:

- **Through a class it takes,** on 0.24.148. The test takes `Asker`, which takes `Console`, and it wrote to the real console.
- **Through `TestServer`,** on 0.24.125. The page takes `Files`, and the test wrote a file to disk.
- **Through an event,** on 0.24.125. A listener takes `Files`, and the test wrote there too.

With a payment provider in that place, the test charges a card. This can happen in any app with PHP# tests today.

Source, the language owner on 12-23, "Agreed" to: "sharp test can use a real database or server. Today the build refuses such a test. PHP# would see from the code which tests are real, and run those every time. It copies Blood."

## sharp

### Capabilities

```diff
  ## Run and test
+ - A PHP# developer can test an app against a real database or server.
+ - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
```

Every other line is unchanged.

### Precedent

```diff
+ - A test on the real thing: Blood's `blood test`. The compiler works out from a test's code whether it reaches the host, such a test's result is never reused, and it runs among the others.
```

One deviation: in Blood a test calls the host directly. In PHP# only a module creates an effect, so the test module names the real one.

### API changes

No command changes. `docs/spec.md`, section 32: a test module may bind a real effect.

```csharp
module : App.Shop
{
    singleton Database = new SystemPostgresDatabase("host=localhost;dbname=shop_test", "shop", "secret");
}
```

The test class takes `Database`, or a class that takes it, as every test takes its services.

### Depends on

unchanged.

## Overlaps

- **#th_sr6upt2nwgmx, the tests an edit can reach.** It owns the walk that finds what a test can reach, and when a test runs. This design owns which effects that walk may find. Both use the one walk, so they agree on which tests are real. The walk is built first.
- **`TestServer`** sends a request through the app's own routes with no server. It stays the way to test an app's own pages. `SystemHttp` is for a server that already runs.

## UX changes

```diff
+ ## Run a test on a real database or server
+ Sees: `sharp test` runs it among the others, and prints the same lines. A database or server that doesn't answer fails the test, with the error's text, file and line, and exits 1.
+ Goes to: the shell.
+
+ ## Take a real effect in a test by mistake
+ Sees: `sharp test` prints "`CheckoutTests.pays` reaches the real `SystemHttp`, through `Checkout`.", then the two lines the test module can hold, and exits 1.
+ Goes to: the shell.
```

The error, whole:

```text
tests/CheckoutTests.sharp:14:17: error[real-effect-in-test]: `CheckoutTests.pays` reaches the
  real `SystemHttp`, through `Checkout`.
 = `App.Shop`'s module binds it, and a test runs on what its own module binds.
 = Help: Bind `FakeHttp` in the test module, or `SystemHttp` to test against the real one.
```

Through a page it reads "through `TestServer<Web>` and `Web`", and through an event "through `OrderPaid`'s listener `SendReceipt`".

## Architecture

1. **One Precedent?** Yes, Blood. The deviation follows PHP#'s own rule that a module creates every effect.
2. **Does each Precedent still hold?** Yes. Dependency injection stays .NET's: its integration tests also bind the real service in the test's own container.
3. **From first principles:** a test is real when an effect it can reach is bound to a real implementation. That is worked out from the bindings, so nothing else marks it.
4. **Does today's Architecture support that?** Not the check. It follows a test class's parameters, and an app is also entered through `TestServer` and through events. So it no longer follows parameters. It reads the walk of everything the test can run, which enters the app in all three ways.
5. **One call per action?** Yes: a binding.

### The rule

1. A test module may bind any effect, fake or real. `check_test_binding` no longer refuses a real one.
2. For each test, the walk of #th_sr6upt2nwgmx gives every service the container builds: for the test class, for the front of a `TestServer`, and for each listener of an event it emits. An effect among them that a base module binds to a real implementation is refused.
3. An effect counts as reached when the test can run a method of it. A page that takes `Files` and never calls it in what the test runs still counts, because `TestServer` can run every route of the page's front.
4. A test module still replaces only effects. `new SystemHttp()` in a test's body is still refused, because only a module creates an effect.

### Which projects this stops

A test that reaches a real effect today stops building until its test module binds that effect. The error names the line to write. Before the push, the builder runs the new `sharp test` on each of our projects that has PHP# tests, and posts how many tests stop in each, because the language owner decides on that number. `sharp build` and running apps are not affected.

### How real tests run

They run at the same time as the others, in the same processes, as Blood's do. Two tests that write the same row can disturb each other, so each creates its own rows. PHP# starts no database and empties none.

### Cost

The check reads a walk `sharp test` makes anyway. `sharp build` doesn't read tests, so it pays nothing. `sharp test` on 1,000 test files may take no longer than before.

## Verification

1. **The core:** the base module binds a real effect, and a test reaches it in each of the three ways: through a class it takes, through `TestServer`, and through an event. Each is refused with its error. Each builds once the test module binds the fake, and once it binds the real one.
2. A `[Test]` sends a request with `SystemHttp` to a server the run started, and passes.
3. A `[Test]` writes a row with `SystemPostgresDatabase` and reads it back. The same with `SystemMySqlDatabase` and `SystemSqliteDatabase`.
4. The two `.phpt` files that hold today's refusals change to the new rule.

## Done when

1. A `[Test]` that sends a request with `SystemHttp` to a running server builds, runs and passes.
2. A `[Test]` that writes and reads a row in a real database builds, runs and passes.
3. Both run again when nothing changed, once #th_sr6upt2nwgmx skips tests.
4. A test that reaches a real effect its test module doesn't bind is refused, through a class it takes, `TestServer` or an event.

## Revisions

1. First version.
2. The check reads the walk of everything a test can run, so it also holds through `TestServer` and events. It says who has the Problem, and counts the tests it stops before the push.
3. constructor is stopped by the refusal today, so rule 1 is a thread of its own and is built first.
