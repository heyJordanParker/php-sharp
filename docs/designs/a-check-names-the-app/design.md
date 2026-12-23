# A check names the app, and the build compiles only the check

## Problem

A PHP# developer can write checks of their own that run inside every build, in an extension host. The host's code sits in the app and can use any class of it. So a build first finds every file that code can reach, compiles those files into a second folder, starts the host on it, and compiles the rest of the app into that folder too.

Who pays: a project with checks, on every build, for as long as it has them. And PHP#, which repairs this second compile again and again: 23 of its 231 fixes since 12-14.

Measured on 12-23 with 0.24.152, one check, and an app of 1,504 files. Wall time, 4 cores of the test host, the median of 5 saves and one first build:

| The project | first build | save | second folder |
| --- | --- | --- | --- |
| has no check | 0.45 s | 0.17 s | none |
| has one check that names one class | 1.12 s | 0.27 s | 115 MB |

Source: PHP#'s daily review of 12-23, problem 1 of `th_yzqutgla65ta`, which Jarvis accepted.

### Cause

A check may run any code of the app, so all of the app has to be there, compiled, before the check starts.

A check needs far less. It names the app: which class, which method. On 12-23 a check that says `typeof(Orders).name()` and `nameof(Orders.total)` printed `App.Shop.Orders.total`, and the engine had loaded one class, the check's own. `Orders` was never loaded. Passing `typeof(Orders)` to a method that reads its `name()` loads nothing either.

Our one project with checks uses the app this way in 49 files: 10 times `nameof`, 67 times `typeof(X)` for its name alone, and two classes it runs. One is a helper of one line, the other an enum.

## sharp/mago

### Capabilities

```diff
  - A PHP# developer can set the extension hosts in sharp.toml.
+ - A PHP# developer can write checks of their own, which run in every build.
+ - A PHP# developer can name any class, method or property of the app in a check, and a rename
+   that forgets the check stops the build.
  - A PHP# developer can inspect the configured extensions.
```

Both added lines hold today and were never written down. One thing goes, which no line named: a check can no longer run code of the app.

### Precedent

```diff
+ - Extension hosts: Swift's macro plugins. A plugin is code of its own, which the compiler builds
+   before the program and which never holds the program's code.
```

`th_ika7yk3twbiz` adds the same Precedent for the native build. One deviation: a Swift macro can't refer to the program at all, and a check can name it, because that is what stops a rename that forgets the check.

### API changes

none. `[extension-hosts.<name>]` keeps its keys, and a check stays in its folder inside the app.

### Depends on

As today.

## Overlaps

- The native build (`th_ika7yk3twbiz`) compiles each host to a program of its own. With this design that program holds the check alone. Without it, it holds each part of the app the check reaches.
- `th_d7nqt43vtme4` makes a save one store of answers. It has one copy of the compiled app to keep right, in place of two.

## UX changes

```diff
  ## Build a project
+ ### A check that runs code of the app
+ Sees: the build stops at the line, and says what to write in its place. Exits 1.
+ Goes to: stays.
```

```text title="sharp build"
app/Checks/PriceRule.sharp:14:21: error[check-runs-the-app]: This check runs `Prices.round`, and a
check runs before the app is compiled.
 = Help: Move `App.Shop.Prices` into `app/Checks/`, where the app can still use it, or only name it,
   as in `nameof(Prices.round)`.
```

What a check may write:

| In a check | Today | After |
| --- | --- | --- |
| `nameof(Orders.total)` | works | works, with the same error after a rename |
| `typeof(Orders)`, for its `name()`, also passed to a method first | works | works, with the same error after a rename |
| a package's class, such as Laravel's `Model` | works | works |
| `Codebase.method("App.Shop.Orders", "total")` | works | works |
| code in the check's own folder, a package, the standard library | works | works |
| `Prices.round(3)`, `new Prices()`, `Status.Paid`, `extends Orders`, `typeof(Orders).fields()` | works | compile error |

The app may use a class in the check's folder, as today. So code both need has one home, and is written once.

That holds for an enum too. A check that compares an attribute's argument with `Audience.Owner` keeps `evaluate()`, which gives the case, once `Audience` sits in the check's folder. `evaluate()` on a constant, a case or a `new` of any other app class throws, and the message names that class and the folder to move it to.

## Architecture

1. **One Precedent:** Swift's macro plugins, with the one deviation above.
2. **The Module's Precedents still hold.** rust-analyzer's salsa is untouched.
3. **From first principles:** a check needs its own code compiled, and the app's declarations to check the names against. The build has read those declarations before any host starts.
4. **Today's Architecture works around it.** It answers "which of the app can this code run?" by walking names from file to file, and then compiles the whole app again to be sure.
5. **One call:** every command starts its hosts through one function, on one set of files.

```text title="sharp build with a check, after"
sharp build
├── read and analyze the app
├── compile the check's own folder        <- the only files a host's folder holds
├── start the host                        <- beside the next step, as today
└── compile the app into .sharp/          <- once
```

What a host's folder holds becomes a fixed list: each file under the host's folder. Today's build already lowers a host's files from the one analysis, ahead of the rest, and that path stays. These go from `compile.rs`:

- `hosts_reach`, `Restored` and `RestoredNames`, the walk from file to file: 271 lines
- `compile_into`, `write_hosts_folder` and `write_hosts`, the second compile of the whole app: 255 lines
- their callers' branches, and the error that tells a developer a class "isn't named from" a host's folder

The hosts' folder in sharp's cache stays, with its lock, and holds the check's own files. A host has to start before the build has accepted the app, so it can't read `.sharp/`.

The new error is one rule in the analyzer. It runs on a file of a host's folder and reports each use of a class outside that folder, the packages and the standard library, unless it stands in `nameof` or `typeof`. On a `typeof` of such a class, only `name()` and `==` are allowed. The rule can't see a `Class<T>` value that reaches `fields()` or `parse` through a method. That call fails when the check runs, and the build prints the class and the check's line.

A check that names a class with a type error still starts, as today, because it never loads that class.

**Decision, for `docs/decisions/`:** a check names the app and never runs it. A host in a package of its own was refused: it can't write `nameof(Orders.total)`, so a rename would no longer stop the build. Compiling only what a host reaches was refused: one name reached 1,500 files.

**What it costs a build:** nothing is added. The table's 0.10 s of a save and 0.68 s of a first build shrink to the host's start and its own files.

**What a project has to do:** move each class its checks run into the checks' folder. The build names every line.

## Verification

1. On the app of 1,504 files with one check, the hosts' folder holds the check's files alone, and no file under `app/Shop/`. Fails today, with 1,505.
2. The same app, 5 saves and 5 first builds alternated with 0.24.152: a save takes at most 0.03 s longer than with no check.
3. Rename `Orders.total` and leave the check: the build stops at the check's line.
4. Each row of the table above, one test per row.
5. A check whose named class has a type error starts, and reports.
6. An attribute's argument that holds an enum case: `evaluate()` gives the case when the enum is in the check's folder, and throws the message above when it is not.
7. On the frozen project, once its checks run no code of the app: the same errors as 0.24.152, line for line.

## Done when

- A build compiles no file of the app for a check: check 1.
- A project's checks report the same errors as before: check 7.
- `hosts_reach`, `compile_into`, `write_hosts_folder` and `write_hosts` are gone from `compile.rs`.

## Revisions

1. First version.
2. What a check does with a class value it passes on, and with an enum case, from the count of our one project with checks.
