# A test runs on a real database or server when its test module binds one

The thread is #th_ztsvou7rhswz.

## Problem

A PHP# developer can't check that an app works with the real database or server it will run on. A test module that binds `SystemHttp` stops the build with `real-effect-in-test`, so such a check is a console program with no test report. How often a project needs one is unknown.

The same rule also lets a test run on the real thing with nobody asking for it. It looks only at what the test class itself takes. On 0.24.148 a test takes `Asker`, `Asker` takes `Console`, and the app's module binds `SystemConsole`. The test builds, passes, and writes to the real console:

```text
INFO Compiled 4 PHP# files into .sharp/.
✔ Test run with 1 test passed after 0.034 seconds.
```

With a payment provider in that place, the test charges a card.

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

- **#th_sr6upt2nwgmx, the tests an edit can reach.** It owns when a test runs. This design tells it which tests are real, and those run every time.
- **`TestServer`** sends a request through the app's own routes with no server. It stays the way to test an app's own pages. `SystemHttp` is for a server that already runs.

## UX changes

```diff
+ ## Run a test on a real database or server
+ Sees: `sharp test` runs it among the others, and prints the same lines. A database or server that doesn't answer fails the test, with the error's text, file and line, and exits 1.
+ Goes to: the shell.
+
+ ## Take a real effect in a test by mistake
+ Sees: `sharp test` prints "`CheckoutTests` reaches the real `SystemHttp`, through `Checkout`.", then the two lines the test module can hold, and exits 1.
+ Goes to: the shell.
```

The error, whole:

```text
tests/CheckoutTests.sharp:9:26: error[real-effect-in-test]: `CheckoutTests` reaches the real
  `SystemHttp`, through `Checkout`.
 = `App.Shop`'s module binds it, and a test runs on what its own module binds.
 = Help: Bind `FakeHttp` in the test module, or `SystemHttp` to test against the real one.
```

## Architecture

1. **One Precedent?** Yes, Blood. The deviation follows PHP#'s own rule that a module creates every effect.
2. **Does each Precedent still hold?** Yes. Dependency injection stays .NET's: its integration tests also bind the real service in the test's own container.
3. **From first principles:** a test is real when an effect it can reach is bound to a real implementation. That is worked out from the bindings, so nothing else marks it.
4. **Does today's Architecture support that?** Yes. `Services` already resolves each service of a test over its test module and the base modules. The check stops at the test class's own parameters, and that is the gap.
5. **One call per action?** Yes: a binding.

### The rule

1. A test module may bind any effect, fake or real. `check_test_binding` no longer refuses a real one.
2. For each test class, the check follows every service the container would build: its parameters, their parameters, and what a binding's expression takes. An effect among them that a base module binds to a real implementation is refused.
3. A test module still replaces only effects. `new SystemHttp()` in a test's body is still refused, because only a module creates an effect.

### Which projects this stops

A project whose tests reach a real effect through another class stops building its tests, until each test module binds that effect. The error names the line to write. Every such test touches something real today without saying so.

### How real tests run

They run at the same time as the others, in the same processes, as Blood's do. Two tests that write the same row can disturb each other, so each creates its own rows. PHP# starts no database and empties none.

### Cost

The check walks each test class's services once in a build that includes tests. `sharp build` doesn't read tests, so it pays nothing. `sharp test` on 1,000 test files may take no longer than before.

## Verification

1. **The core:** a test that takes `Checkout`, which takes `Http`, with `SystemHttp` in the base module, is refused with the error above. It builds once the test module binds `FakeHttp`, and once it binds `SystemHttp`.
2. A `[Test]` sends a request with `SystemHttp` to a server the run started, and passes.
3. A `[Test]` writes a row with `SystemPostgresDatabase` and reads it back. The same with `SystemMySqlDatabase` and `SystemSqliteDatabase`.
4. The two `.phpt` files that hold today's refusals change to the new rule.

## Done when

1. A `[Test]` that sends a request with `SystemHttp` to a running server builds, runs and passes.
2. A `[Test]` that writes and reads a row in a real database builds, runs and passes.
3. Both run again when nothing changed, once #th_sr6upt2nwgmx skips tests.
4. A test that reaches a real effect its test module doesn't bind is refused, at any depth.

## Revisions

1. First version.
