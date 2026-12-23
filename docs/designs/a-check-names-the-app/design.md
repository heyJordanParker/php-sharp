# A check reads the app and never runs it, so a build compiles the app once

## Problem

A PHP# developer can write checks of their own that run inside every build. A check can run any code of the app. So a build first finds every file the check can reach, compiles those into a second folder, starts the check on it, and compiles the rest of the app into that folder too.

A project with checks pays for it on every build. PHP# pays by repairing this second compile again and again.

Measured on 12-23 with 0.24.152 on an app of 1,504 files, 4 cores of the test host, the median of 5 saves and one first build:

| The project | first build | save | second folder |
| --- | --- | --- | --- |
| has no check | 0.45 s | 0.17 s | none |
| has one check that names one class | 1.12 s | 0.27 s | 115 MB |

Starting a check on its own files costs 0.05 s of a first build and 0.01 s of a save, measured on a project of 6 files. So this app would take about 0.50 s and 0.18 s.

Source: PHP#'s daily review of 12-23, problem 1 of `th_yzqutgla65ta`. The checks themselves are the language owner's request of 12-17:

> but 3rd party code might want to add MORE chekcs on top. where do they add & how? like mago can have checks

### Cause

A check may run any code of the app, so all of the app has to be compiled before the check starts.

A check needs far less. It names the app: which class, which method, which case of an enum. On 12-23 a check that says `typeof(Orders).name()` and `nameof(Orders.total)` printed `App.Shop.Orders.total`, and the engine had loaded one class, the check's own. Passing `typeof(Orders)` to a method that reads its `name()` loaded nothing either.

Our one project with checks uses the app this way in 49 files: 10 times `nameof`, 67 times `typeof(X)` for its name alone, one enum case in an attribute, and one helper of one line, which it runs.

### Which repairs end

Since 12-14, 23 of PHP#'s 231 fixes and speedups are on the checks' start and compile:

- **14 can't come back.** 10 were for a file of the app whose error stopped the check, crashed the build or slowed each save. 4 were for the second compile's own analysis and its copies of the app's files.
- **9 stay as they are.** The check's own files keep a folder and its lock (2), a check still loads the library (2), still starts beside the build (1), and still takes part in the analysis (4).

## sharp/mago

### Capabilities

```diff
  - A PHP# developer can set the extension hosts in sharp.toml.
+ - A PHP# developer can write checks of their own, which run in every build.
+ - A PHP# developer can name any class, method, property or enum case of the app in a check, and a
+   rename that forgets the check stops the build.
  - A PHP# developer can inspect the configured extensions.
```

Both hold today, and were never written down. One thing goes, which no line named: a check can no longer run code of the app.

### Precedent

```diff
+ - A project's own checks: Roslyn's analyzers. An analyzer gets the program as the compiler read it,
+   an attribute's arguments included, and never runs the program's code.
```

Roslyn is already the Precedent of PHP#'s type checker.

One deviation: a Roslyn analyzer is a project of its own and names the program in text. A PHP# check sits in the app and names it in code, because that is what stops the build after a rename.

### API changes

`nameof` takes an enum case, as C#'s does, and gives its name:

```diff lang="csharp"
- nameof(Audience.Owner);   // compile error: Audience.Owner is no property, field or method
+ nameof(Audience.Owner);   // "Owner"
```

`Sharp.Analysis` gives an attribute's argument as Roslyn's `TypedConstant` does, by its kind and its parts, and creates no value of the app:

```diff lang="csharp" title="ConstantExpression and AttributeMetadata"
  kind, value, constant, items, arguments
+ public bool isCase<T>(Class<T> type, string name)
- public Any? evaluate()
- public Map<int|string, Any?> evaluateArguments()
- public Object newInstance()
```

- `isCase(typeof(Audience), nameof(Audience.Owner))` compares the names the source holds. It is false for a case of another enum and for an argument that is no case.
- `value` still gives a text, a number or a boolean, and `items` a list.
- Our one project with checks calls `evaluate()` once, for that case, and the other two never.

`[extension-hosts.<name>]` keeps its keys, and a check stays in its folder inside the app.

### Depends on

As today.

## Overlaps

- The native build (`th_ika7yk3twbiz`) compiles each host to a program of its own, which now holds the check alone. Its design names Swift's macro plugins as the hosts' Precedent, and the line above replaces that one.
- `th_d7nqt43vtme4` makes a save one store of answers. It has one copy of the compiled app to keep right, in place of two.

## UX changes

```diff
  ## Build a project
+ ### A check that runs code of the app
+ Sees: the build stops at the line, and says what to write in its place. Exits 1.
+ Goes to: stays.
```

```text title="sharp build"
app/Checks/PriceRule.sharp:14:21: error[check-runs-the-app]: This check runs `Prices.round`. A check
reads the app and never runs it.
 = Help: Name it, as in `nameof(Prices.round)`, or move it to a package
   that the app and the check both use.
```

| In a check | After |
| --- | --- |
| `nameof(Orders.total)`, `typeof(Orders)` for its `name()`, every method of `Codebase` | works as today |
| the check's own folder, a package's class, the standard library | works as today |
| an attribute's argument compared with `Audience.Owner` | `isCase(typeof(Audience), nameof(Audience.Owner))` |
| `Prices.round(3)`, `new Prices()`, `extends Orders`, `typeof(Orders).fields()` | compile error |

No class of the app moves for a check that names it. A rule that the app and a check both have to run goes into a package in the project's own folder, listed with `path` in `sharp.toml`. Both then run the one copy. On 12-23, with 0.24.152, an app and its check both ran `Prices.round` from `packages/pricing/`.

## Architecture

1. **One Precedent:** Roslyn's analyzers, with the one deviation above.
2. **The Module's Precedents still hold,** rust-analyzer's salsa included.
3. **From first principles:** a check needs its own code compiled, and the app's declarations to read and to check names against. The build has both before any check starts.
4. **Today's Architecture works around it.** It walks names from file to file to learn which code a check could run, and then compiles the whole app again to be sure.
5. **One call:** every command starts its checks through one function, on one set of files.

```text title="sharp build with a check, after"
sharp build
├── read and analyze the app
├── compile the check's own folder        <- and the PHP# packages it uses, into the second folder
├── start the check                       <- beside the next step, as today
└── compile the app into .sharp/          <- once
```

Today's build already lowers the check's files from the one analysis, ahead of the rest, and that path stays. These go from `compile.rs`, 526 lines: `hosts_reach`, `Restored` and `RestoredNames`, which walk from file to file, and `compile_into`, `write_hosts_folder` and `write_hosts`, which compile the whole app again.

A PHP# package has no compiled files of its own, so the second folder also holds each package the check's files import, whole, with the packages those list. That is read from the package lists, with no walk through files.

The second folder stays in sharp's cache with its lock. A check starts before the build has accepted the app, so it can't read `.sharp/`.

The new error is one rule in the analyzer. On a file of a host's folder it reports each use of a class outside that folder, the packages and the standard library, unless it stands in `nameof` or `typeof`. On a `typeof` of such a class, only `name()` and `==` are allowed. The rule can't see a `Class<T>` value that reaches `fields()` through a method. That call fails when the check runs, and the build prints the class and the check's line.

**Decision, for `docs/decisions/`:** a check reads the app and never runs it. A host in a package of its own was refused: it can't write `nameof(Orders.total)`, so a rename would no longer stop the build. Moving what a check compares with into its folder was refused: a rule of the app would live beside its lints. Compiling only what a check reaches was refused: one name reached 1,500 files.

## Verification

1. On the app of 1,504 files with one check, the second folder holds the check's files alone, and with a package both use, that package's files too. Fails today.
2. The same app, 5 saves and 5 first builds alternated with 0.24.152: a save takes at most 0.03 s longer than with no check.
3. Rename `Orders.total`, then `Audience.Owner`, and leave the check: each build stops at the check's line.
4. One test per row of the table above, and one of a package that the app and the check both run.
5. A check whose named class has a type error starts, and reports.
6. `isCase` on the case, another case, a case of another enum, and a boolean: true, then false three times.
7. On the frozen project, once its checks run no code of the app: the same errors as 0.24.152, line for line.

## Done when

- A build compiles no file of the app for a check: check 1.
- A project's checks report the same errors as before: check 7.

## Revisions

1. First version.
2. What a check does with a class value it passes on, and with an enum case.
3. An enum stays in the app, and `isCase` and `nameof` name its case. The Precedent is Roslyn. The repairs that end are counted.
4. Wording.
5. A rule that both the app and a check run goes into a package, tried on 0.24.152. What a build takes after.
