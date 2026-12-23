# The published library runs on every machine

## Problem

A project that uses one of the four `Sharp.Psr` classes stops on its first load of it. `Sharp.Psr.Container` lets a framework's container ask PHP#'s for a class, and `Sharp.Psr.ListenerProvider` gives a framework's events to PHP# listeners. So an app that joins PHP# to a framework this way can't run at all, not even its framework's `--version` command. One project hit it as it moved to 0.24.125. How many others are hit is unknown.

```text
library/Sharp/Psr/Container.sharp is out of date
(/home/runner/work/php-sharp/php-sharp/sharp/harness/Psr/Container/ContainerExceptionInterface.php
changed). Run sharp build.
```

`sharp build` can't help, since a project's build never compiles the library.

**Source:** a consuming project's trial of the released 0.24.125. I got the same refusal from all four classes in its image, in a small Composer project. `Sharp.InvalidOperationException` loads there. The build of 0.24.133 holds the same paths.

**Root cause:** a compiled file names each file it was compiled from, and the engine refuses it once one of them changed or is gone. The library is compiled on a CI machine from `sharp/composer`, whose `mago.toml` includes the PSR interfaces from `../harness/Psr`. That folder is outside the package, so its files are named by their full path on that machine. No other machine has them. The include came with the four classes, first released in 0.24.88.

**Why no check caught it:** the compiler's tests put the interfaces in the package's `vendor/`, and a compiled file names no file of `vendor/`. The archive check loads none of the four classes. It also compiles the library itself, in the repository's folder, which is still there when the project runs, so every path in the compiled files exists.

## sharp

### Capabilities

unchanged. `docs/spec.md` promises both classes, in "The container implements PSR-11" and in "A plain PHP library's own events reach PHP# listeners through PSR-14".

### Precedent

unchanged: the .NET CLI. A compiled .NET library names each library it uses by name and version, never by its path on the machine that built it.

### API changes

none.

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes. No part is added.
2. **Does it still hold?** Yes.
3. **From first principles:** a compiled file names a file so that an edit of it is noticed. The user of a published library can edit only what the package holds, and its `composer.json` states the versions of the rest.
4. **Does today's Architecture support that?** Yes. `is_source` in `crates/orchestrator/src/service/incremental_analysis/compile.rs` already leaves out `vendor/`, because `composer.lock` stands for it.

### The library's compile names no file outside its package

The compile command already knows the library's own compile, from `is_standard_library_package`. The compile of that package will count no file outside the package's folder as a source, beside the files of `vendor/`. So neither a compiled file nor the generation's list names one.

A project's compile stays as it is. A file of an `includes` folder outside a project is still named by its full path, and an edit of it is still noticed, as `symlinked_input.phpt` tests.

An edit of the PSR interfaces in the PHP# repository still compiles the library again, because the compile's own record in `.sharp/inputs.json` lists every file under `includes`. That record is never read when a program runs.

### The archive check loads a library whose build folder is gone

`.github/actions/archive/check` will copy `sharp/composer`, `sharp/harness` and `sharp/bin/package-library` to a temporary folder, compile and package the library there, and delete that folder before the project restores. The project then has what a user has. A script in the project will load each class twice, once for each copy of the library a program can run on:

| Copy | Compiled at | Gone when it loads |
| --- | --- | --- |
| the Composer package | the temporary folder | on Linux and macOS |
| `libexec/sharp/library`, beside `sharp` | the folder the release's build used | on the clean Debian. The Mac's job builds and checks in one folder |

I ran these steps on the released 0.24.125. Each copy loaded 266 classes and refused the four `Sharp.Psr` ones.

**Rejected:**

- **Compile against Composer's copy in the package's `vendor/`.** Each of the four places that compile the library would first have to install packages there.
- **Ship the PSR interfaces in the library.** A project would then hold two declarations of each.
- **Let the engine accept a named file that is gone.** A project whose file was deleted would then run old code.

## Verification

- `sharp/mago/tests/compile.rs`, fails today: the library's package compiles with the PSR interfaces in a folder beside it, that folder is deleted, and each `Sharp.Psr` class loads.
- `sharp/mago/tests/compile.rs`, fails today: no path in that compile's generation list is absolute.
- `sharp/mago/tests/compile.rs`: an edit of an interface in that folder compiles the library again.
- `.github/actions/archive/check`, fails today: it loads every class of the library that a project can name, all but `Sharp.Analysis` and `Sharp.Internal`, from both copies, as the next section says. A class that doesn't load fails the check by name.
- `Zend/tests/sharp/symlinked_input.phpt` passes unchanged.

## Done when

Each line passes before the push to master, on the `sharp` its CI run built, on a machine that isn't the one that built it.

1. In a Composer project that requires `heyjordanparker/php-sharp-composer`, `sharp run` of a script loads `Sharp.Psr.Container`, `ContainerException`, `NotFoundException` and `ListenerProvider`, and `new Container().has("Missing")` gives false.
2. The archive check's log shows, for each of the two copies, how many classes loaded and that none failed. The same check on the commit before the fix fails and names the four `Sharp.Psr` classes.
3. No compiled file or generation list names a file under `sharp/harness`, in the archive's `library/` and in the Composer package `sharp/bin/package-library` writes.

## Revisions

1. First version.
2. The archive check deletes the folder it compiled the library in, and loads both copies.
