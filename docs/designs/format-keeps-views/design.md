# `sharp format` keeps every view

## Problem

A developer of a web project loses the text of each view on the first `sharp format`, unless git holds it. `sharp new web` writes a view, so every new web project is hit. How many projects ran it is unknown.

A view is a `.sharphtml` file. The compiler turns it into a PHP# class in memory and reads that class. Four things break, all in the released 0.24.125:

| What the developer runs | What happens |
| --- | --- |
| `sharp format` on a new web project | exits 1, and `HomePage.sharphtml` holds 23,293 bytes of generated PHP# |
| `sharp format --verify-no-changes` there | exits 1, naming a view nobody changed |
| `sharp format`, with a call in the view that misses `await` | tries its fix at the wrong place in the view, and reports a bug in mago |
| `sharp build`, with the same call | quotes `c async void` for the line `this.pause();` |

**Source:** the bugs builder hit the first on a new web project. I hit the other three as I reproduced it.

**Root cause:** a view has two texts, the file's own from `File::contents()` and the class's from `File::sharp_source()`. Every position the parser gives counts in the class. The code above uses such a position, or the class's formatted text, on the file's own text.

## sharp

### Capabilities

unchanged. "A PHP# developer can format a project" holds again for a project with a view.

### Precedent

unchanged: the .NET CLI. A user of `dotnet format` reports in dotnet/format issue 1729 that it finds nothing in the C# of a `.razor` file.

### API changes

none.

### Depends on

unchanged.

## Overlaps

`sharp move` stops with a panic in a project with a view, from the same root cause. It changed no file in my run, and its fix has to decide how a view moves, so it is a thread of its own.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes. No part is added.
2. **Does it still hold?** Yes.
3. **From first principles:** a tool writes a file only from that file's own text, and a position is read only in the text it counts in.
4. **Does today's Architecture support that?** Yes. `File` already gives both texts, and `File::lowered()` says when they differ. The callers picked the wrong one.

### The formatter returns a view as it is

`Formatter::format_file` in `crates/formatter/src/lib.rs` is the one way into the formatter, for a project, a named file, stdin and staged files. For a file whose `lowered()` is some, it will return the file's `contents()` before it parses. Each caller then finds the file unchanged.

### No fix edits a view

An error's report already leaves out each edit of a view, in `in_contents` of `crates/reporting/src/reporter.rs`. Applying the fixes doesn't.

`IssueProcessor::process_issues` in `src/service/mod.rs` will drop the edits of every issue that edits a view, before it either reports or applies them. The line in `in_contents` that leaves them out is deleted. An issue that edits a view and a `.sharp` file applies neither edit, so no fix is left half done. `sharp build` still shows the error, and the developer fixes the view by hand.

### The analyzer reads the text its positions count in

Each read of `File::contents()` in `crates/analyzer/src` will become `sharp_source()`, and so will the one in `crates/codex/src/scanner/function_like.rs`. For every other file the two are the same text.

`crates/analyzer/clippy.toml` will refuse the wrong one from then on. Clippy already runs in the build of the tests.

```toml title="crates/analyzer/clippy.toml"
{ path = "mago_database::file::File::contents", reason = "a position counts in File::sharp_source()" },
```

**Rejected:**

- **Format the `@code` block and leave the markup.** Nobody asked for it, and the .NET command doesn't do it.
- **Leave `.sharphtml` files out of the files `sharp format` reads.** Its analyzer pass needs the class of each view a `.sharp` file uses.
- **Move each edit from the class back to the view.** An edit can cover text the compiler wrote, which has no place in the view.

## Verification

Each fails today, unless it says otherwise:

- `crates/formatter/tests/sharp.rs`: a view formats to its own bytes, and so does a view with a mistake in it.
- `tests/compile.rs`: `sharp format` in a new web project exits 0, changes no byte of the view, and still formats a `.sharp` file beside it.
- `tests/compile.rs`: `sharp format --verify-no-changes` exits 0 there.
- `tests/sharp.rs`, beside the other view errors: a call that misses `await` is quoted as `this.pause()`.
- `tests/compile.rs`: `sharp format` on that view leaves it unchanged, and prints no "This is a bug in Mago".

## Done when

Each line passes before the push to master, on the `sharp` its CI run built.

1. In a new web project, `sharp format` exits 0 and `cmp` finds `app/Home/HomePage.sharphtml` unchanged. `sharp build` exits 0 after it.
2. `sharp format --verify-no-changes` exits 0 there.
3. With a call that misses `await` in the view, `sharp format` leaves the view unchanged and reports no bug in mago, and `sharp build` quotes `this.pause()`.

## Revisions

1. First version.
